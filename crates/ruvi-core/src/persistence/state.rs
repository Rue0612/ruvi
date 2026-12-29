//! Global persistent editor state (`<data_dir>/state.bin`).

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::limits::{Limits, read_saved};
use super::{PersistenceError, decode_standard_framed, encode_framed, write_secure_atomic};

/// 8-byte magic header identifying Ruvi persistent state files.
pub const STATE_MAGIC: [u8; 8] = *b"RUVISTAT";

/// Current binary format version for `state.bin`.
pub const STATE_FORMAT_VERSION: u32 = 1;

/// Maximum permitted uncompressed payload size for `state.bin` (`16 MiB`).
pub const MAX_STATE_UNCOMPRESSED_BYTES: usize = 16 * 1024 * 1024;

/// What may be read from `state.bin`, whose lists are all short.
const LIMITS: Limits = Limits {
    payload: MAX_STATE_UNCOMPRESSED_BYTES,
    structure: 1024 * 1024,
};

/// Maximum number of entries retained in [`PersistentState::mru_files`].
pub const MAX_MRU_FILES: usize = 200;

/// Maximum number of entries retained in [`PersistentState::command_history`].
pub const MAX_CMD_HISTORY: usize = 500;

/// Maximum number of entries retained in [`PersistentState::search_history`].
pub const MAX_SEARCH_HISTORY: usize = 500;

/// Maximum number of entries retained in [`PersistentState::last_cursors`].
pub const MAX_CURSOR_POSITIONS: usize = 1000;

/// Last-known cursor position stored for a file path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedCursorPos {
    /// 0-based buffer row.
    pub row: usize,
    /// 0-based UTF-8 byte column within `row`.
    pub byte_col: usize,
}

/// Persisted global mark (`'A'..='Z'` / `'0'..='9'`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedGlobalMark {
    /// Target file path.
    pub path: PathBuf,
    /// 0-based buffer row.
    pub row: usize,
    /// 0-based UTF-8 byte column within `row`.
    pub byte_col: usize,
}

/// Cross-session persisted MRU list, histories, global marks, and cursor positions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentState {
    /// Most-recently-used file paths (index `0` is most recent).
    pub mru_files: Vec<PathBuf>,
    /// Ex command-line history (oldest to newest).
    pub command_history: Vec<String>,
    /// Search pattern history (oldest to newest).
    pub search_history: Vec<String>,
    /// Global marks keyed by mark character.
    pub global_marks: BTreeMap<char, PersistedGlobalMark>,
    /// Last cursor position per file path.
    pub last_cursors: BTreeMap<PathBuf, PersistedCursorPos>,
}

impl PersistentState {
    /// Loads [`PersistentState`] from `path`, returning `Self::default()` if the file is absent.
    pub fn load(path: &Path) -> Result<Self, PersistenceError> {
        let bytes = match read_saved(path, LIMITS) {
            Err(PersistenceError::Io(err)) if err.kind() == ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            read => read?,
        };

        decode_standard_framed(&bytes, &STATE_MAGIC, STATE_FORMAT_VERSION, LIMITS)
    }

    /// Serializes, compresses, and atomically writes this state to `path` (`0o600` on Unix).
    pub fn save(&self, path: &Path) -> Result<(), PersistenceError> {
        let encoded = encode_framed(
            &STATE_MAGIC,
            STATE_FORMAT_VERSION,
            MAX_STATE_UNCOMPRESSED_BYTES,
            &[],
            self,
        )?;
        write_secure_atomic(path, &encoded)?;
        Ok(())
    }

    /// Records `path` at the front of `mru_files`, deduplicating and capping at [`MAX_MRU_FILES`].
    pub fn record_mru(&mut self, path: PathBuf) {
        self.mru_files.retain(|p| p != &path);
        self.mru_files.insert(0, path);
        self.mru_files.truncate(MAX_MRU_FILES);
    }

    /// Appends `cmd` to `command_history`, skipping empty strings and consecutive duplicates.
    pub fn push_command_history(&mut self, cmd: String) {
        push_bounded_history(&mut self.command_history, cmd, MAX_CMD_HISTORY);
    }

    /// Appends `pattern` to `search_history`, skipping empty strings and consecutive duplicates.
    pub fn push_search_history(&mut self, pattern: String) {
        push_bounded_history(&mut self.search_history, pattern, MAX_SEARCH_HISTORY);
    }

    /// Stores the last cursor position for `path`, evicting non-MRU entries if over [`MAX_CURSOR_POSITIONS`].
    pub fn set_last_cursor(&mut self, path: &Path, row: usize, byte_col: usize) {
        self.last_cursors
            .insert(path.to_path_buf(), PersistedCursorPos { row, byte_col });

        if self.last_cursors.len() <= MAX_CURSOR_POSITIONS {
            return;
        }

        let mru_set: BTreeSet<PathBuf> = self.mru_files.iter().cloned().collect();
        let excess = self.last_cursors.len() - MAX_CURSOR_POSITIONS;
        let non_mru_evict: Vec<PathBuf> = self
            .last_cursors
            .keys()
            .filter(|k| k.as_path() != path && !mru_set.contains(*k))
            .take(excess)
            .cloned()
            .collect();
        for key in non_mru_evict {
            self.last_cursors.remove(&key);
        }

        if self.last_cursors.len() > MAX_CURSOR_POSITIONS {
            for mru_path in self.mru_files.iter().rev() {
                if self.last_cursors.len() <= MAX_CURSOR_POSITIONS {
                    break;
                }
                if mru_path.as_path() != path {
                    self.last_cursors.remove(mru_path);
                }
            }
        }

        if self.last_cursors.len() > MAX_CURSOR_POSITIONS {
            let extra = self.last_cursors.len() - MAX_CURSOR_POSITIONS;
            let fallback_evict: Vec<PathBuf> = self
                .last_cursors
                .keys()
                .filter(|k| k.as_path() != path)
                .take(extra)
                .cloned()
                .collect();
            for key in fallback_evict {
                self.last_cursors.remove(&key);
            }
        }
    }

    /// Returns the persisted cursor position for `path`, if recorded.
    #[must_use]
    pub fn last_cursor(&self, path: &Path) -> Option<PersistedCursorPos> {
        self.last_cursors.get(path).copied()
    }

    /// Sets or updates a persisted global mark.
    pub fn set_global_mark(&mut self, name: char, mark: PersistedGlobalMark) {
        self.global_marks.insert(name, mark);
    }
}

fn push_bounded_history(history: &mut Vec<String>, item: String, max_len: usize) {
    if item.is_empty() || history.last() == Some(&item) {
        return;
    }
    history.push(item);
    if history.len() > max_len {
        let excess = history.len() - max_len;
        history.drain(..excess);
    }
}
