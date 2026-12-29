//! Persistent per-file undo/redo history (`<undo_dir>/<path_hash>.undo`).

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::buffer::{Buffer, UndoEntrySnapshot, UndoHistorySnapshot};
use crate::coords::{ByteIdx, CharIdx};
use crate::extmarks::{ExtmarkId, ExtmarkSnapshot};
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin, UndoGroupId};

use super::limits::{Limits, read_saved};
use super::{
    PersistenceError, decompress_and_deserialize, encode_framed, path_hash_hex, rope_sha256,
    write_secure_atomic,
};

/// 8-byte magic header identifying Ruvi undo files.
pub const UNDOFILE_MAGIC: [u8; 8] = *b"RUVIUNDO";

/// Current binary format version for Ruvi undo files.
pub const UNDOFILE_FORMAT_VERSION: u32 = 1;

/// Maximum permitted uncompressed payload size for an undo file (`64 MiB`).
pub const MAX_UNDOFILE_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// Maximum bytes of an undo file that are not text (`8 MiB`): room for some
/// 900,000 replacements.
pub(crate) const MAX_UNDOFILE_STRUCTURE_BYTES: usize = 8 * 1024 * 1024;

const LIMITS: Limits = Limits {
    payload: MAX_UNDOFILE_UNCOMPRESSED_BYTES,
    structure: MAX_UNDOFILE_STRUCTURE_BYTES,
};

const UNDOFILE_HEADER_LEN: usize = 8 + 4 + 32 + 4;

/// Outcome of attempting to load a persisted undo file for a [`Buffer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoLoadResult {
    /// Undo history matched the buffer's SHA-256 digest and was restored.
    Loaded,
    /// No undo file exists yet for the target path.
    NotFound,
    /// Undo file belongs to different disk content (`content_sha256` mismatch); buffer untouched.
    HashMismatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum UndoWireTxOrigin {
    User,
    InsertGroup,
    Undo,
    Redo,
    External,
}

impl From<TxOrigin> for UndoWireTxOrigin {
    fn from(origin: TxOrigin) -> Self {
        match origin {
            TxOrigin::User => Self::User,
            TxOrigin::InsertGroup => Self::InsertGroup,
            TxOrigin::Undo => Self::Undo,
            TxOrigin::Redo => Self::Redo,
            TxOrigin::External => Self::External,
        }
    }
}

impl From<UndoWireTxOrigin> for TxOrigin {
    fn from(origin: UndoWireTxOrigin) -> Self {
        match origin {
            UndoWireTxOrigin::User => Self::User,
            UndoWireTxOrigin::InsertGroup => Self::InsertGroup,
            UndoWireTxOrigin::Undo => Self::Undo,
            UndoWireTxOrigin::Redo => Self::Redo,
            UndoWireTxOrigin::External => Self::External,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UndoWireEdit {
    start: usize,
    old_end: usize,
    replacement: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UndoWireTransaction {
    edits: Vec<UndoWireEdit>,
    cursor_before: Option<usize>,
    cursor_after: Option<usize>,
    group_id: Option<u64>,
    origin: UndoWireTxOrigin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UndoWireExtmarkPos {
    id: u64,
    start: usize,
    end: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UndoWireEntry {
    inverses: Vec<UndoWireTransaction>,
    extmarks_before: Vec<UndoWireExtmarkPos>,
    marks_before: BTreeMap<char, usize>,
    group_id: Option<u64>,
    origin: UndoWireTxOrigin,
    cursor_before: Option<usize>,
    cursor_after: Option<usize>,
    state_before: u64,
    state_after: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UndoWireHistory {
    undo_stack: Vec<UndoWireEntry>,
    redo_stack: Vec<UndoWireEntry>,
    current_state_id: u64,
    saved_state_id: Option<u64>,
    next_state_id: u64,
    next_undo_group: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct UndoWirePayload {
    target_path: PathBuf,
    history: UndoWireHistory,
}

impl UndoWirePayload {
    fn from_snapshot(target_path: &Path, snapshot: UndoHistorySnapshot) -> Self {
        Self {
            target_path: target_path.to_path_buf(),
            history: UndoWireHistory {
                undo_stack: snapshot
                    .undo_stack
                    .into_iter()
                    .map(UndoWireEntry::from_snapshot)
                    .collect(),
                redo_stack: snapshot
                    .redo_stack
                    .into_iter()
                    .map(UndoWireEntry::from_snapshot)
                    .collect(),
                current_state_id: snapshot.current_state_id,
                saved_state_id: snapshot.saved_state_id,
                next_state_id: snapshot.next_state_id,
                next_undo_group: snapshot.next_undo_group,
            },
        }
    }

    /// Bytes of the paths and replaced text it holds.
    fn text_len(&self) -> usize {
        let history = &self.history;
        let replaced: usize = history
            .undo_stack
            .iter()
            .chain(&history.redo_stack)
            .flat_map(|entry| &entry.inverses)
            .flat_map(|tx| &tx.edits)
            .map(|edit| edit.replacement.len())
            .sum();
        self.target_path.as_os_str().len() + replaced
    }

    /// Refuses a history with more structure than [`load_undo_file`] reads.
    fn check_structure(&self) -> Result<(), PersistenceError> {
        let size = postcard::experimental::serialized_size(self)
            .map_err(|e| PersistenceError::Serialize(e.to_string()))?;
        let structure = size.saturating_sub(self.text_len());
        if structure > LIMITS.structure {
            return Err(PersistenceError::PayloadTooLarge {
                size: structure,
                limit: LIMITS.structure,
            });
        }
        Ok(())
    }

    fn into_snapshot(self) -> Result<UndoHistorySnapshot, PersistenceError> {
        let undo_stack = self
            .history
            .undo_stack
            .into_iter()
            .map(UndoWireEntry::into_snapshot)
            .collect::<Result<Vec<_>, _>>()?;
        let redo_stack = self
            .history
            .redo_stack
            .into_iter()
            .map(UndoWireEntry::into_snapshot)
            .collect::<Result<Vec<_>, _>>()?;

        Ok(UndoHistorySnapshot {
            undo_stack,
            redo_stack,
            current_state_id: self.history.current_state_id,
            saved_state_id: self.history.saved_state_id,
            next_state_id: self.history.next_state_id,
            next_undo_group: self.history.next_undo_group,
        })
    }
}

impl UndoWireEntry {
    fn from_snapshot(entry: UndoEntrySnapshot) -> Self {
        let extmarks_before = entry
            .extmarks_before
            .positions()
            .iter()
            .map(|&(id, start, end)| UndoWireExtmarkPos {
                id: id.0,
                start: start.0,
                end: end.map(|b| b.0),
            })
            .collect();

        let marks_before = entry
            .marks_before
            .into_iter()
            .map(|(ch, byte)| (ch, byte.0))
            .collect();

        let inverses = entry
            .inverses
            .into_iter()
            .map(|tx| UndoWireTransaction {
                edits: tx
                    .changes
                    .edits()
                    .iter()
                    .map(|e| UndoWireEdit {
                        start: e.start.0,
                        old_end: e.old_end.0,
                        replacement: e.replacement.clone(),
                    })
                    .collect(),
                cursor_before: tx.cursor_before.map(|c| c.0),
                cursor_after: tx.cursor_after.map(|c| c.0),
                group_id: tx.group_id.map(|g| g.0),
                origin: tx.origin.into(),
            })
            .collect();

        Self {
            inverses,
            extmarks_before,
            marks_before,
            group_id: entry.group_id.map(|g| g.0),
            origin: entry.origin.into(),
            cursor_before: entry.cursor_before.map(|c| c.0),
            cursor_after: entry.cursor_after.map(|c| c.0),
            state_before: entry.state_before,
            state_after: entry.state_after,
        }
    }

    fn into_snapshot(self) -> Result<UndoEntrySnapshot, PersistenceError> {
        let mut inverses = Vec::with_capacity(self.inverses.len());
        for tx in self.inverses {
            let edits = tx
                .edits
                .into_iter()
                .map(|e| Edit::new(ByteIdx(e.start), ByteIdx(e.old_end), e.replacement))
                .collect();
            let changes = ChangeSet::from_sorted_edits(edits)
                .map_err(|e| PersistenceError::Deserialize(e.to_string()))?;
            inverses.push(Transaction::new(
                changes,
                tx.cursor_before.map(CharIdx),
                tx.cursor_after.map(CharIdx),
                tx.group_id.map(UndoGroupId),
                tx.origin.into(),
            ));
        }

        let extmark_positions = self
            .extmarks_before
            .into_iter()
            .map(|p| (ExtmarkId(p.id), ByteIdx(p.start), p.end.map(ByteIdx)))
            .collect();

        let marks_before = self
            .marks_before
            .into_iter()
            .map(|(ch, byte)| (ch, ByteIdx(byte)))
            .collect();

        Ok(UndoEntrySnapshot {
            inverses,
            extmarks_before: ExtmarkSnapshot::from_positions(extmark_positions),
            marks_before,
            group_id: self.group_id.map(UndoGroupId),
            origin: self.origin.into(),
            cursor_before: self.cursor_before.map(CharIdx),
            cursor_after: self.cursor_after.map(CharIdx),
            state_before: self.state_before,
            state_after: self.state_after,
        })
    }
}

/// Returns the undo file path `<undo_dir>/<path_hash_hex(target_path)>.undo`.
#[must_use]
pub fn undo_file_path(undo_dir: &Path, target_path: &Path) -> PathBuf {
    undo_dir.join(format!("{}.undo", path_hash_hex(target_path)))
}

/// Serializes, compresses, and atomically writes `buffer`'s undo history for `target_path`.
pub fn save_undo_file(
    undo_dir: &Path,
    target_path: &Path,
    buffer: &Buffer,
) -> Result<PathBuf, PersistenceError> {
    let content_sha256 = rope_sha256(buffer.rope());
    let wire = UndoWirePayload::from_snapshot(target_path, buffer.export_undo_history());
    wire.check_structure()?;
    let encoded = encode_framed(
        &UNDOFILE_MAGIC,
        UNDOFILE_FORMAT_VERSION,
        MAX_UNDOFILE_UNCOMPRESSED_BYTES,
        &content_sha256,
        &wire,
    )?;

    let out_path = undo_file_path(undo_dir, target_path);
    write_secure_atomic(&out_path, &encoded)?;
    Ok(out_path)
}

/// Loads and restores persisted undo history for `target_path` if its content hash matches `buffer`.
pub fn load_undo_file(
    undo_dir: &Path,
    target_path: &Path,
    buffer: &mut Buffer,
) -> Result<UndoLoadResult, PersistenceError> {
    let path = undo_file_path(undo_dir, target_path);
    let bytes = match read_saved(&path, LIMITS) {
        Err(PersistenceError::Io(e)) if e.kind() == ErrorKind::NotFound => {
            return Ok(UndoLoadResult::NotFound);
        }
        read => read?,
    };

    if bytes.len() < UNDOFILE_HEADER_LEN || bytes[..8] != UNDOFILE_MAGIC {
        return Err(PersistenceError::CorruptHeader {
            expected_magic: &UNDOFILE_MAGIC,
        });
    }

    let version = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if version != UNDOFILE_FORMAT_VERSION {
        return Err(PersistenceError::UnsupportedVersion(version));
    }

    let mut content_sha256 = [0u8; 32];
    content_sha256.copy_from_slice(&bytes[12..44]);

    let uncompressed_len =
        u32::from_le_bytes([bytes[44], bytes[45], bytes[46], bytes[47]]) as usize;
    if uncompressed_len > MAX_UNDOFILE_UNCOMPRESSED_BYTES {
        return Err(PersistenceError::PayloadTooLarge {
            size: uncompressed_len,
            limit: MAX_UNDOFILE_UNCOMPRESSED_BYTES,
        });
    }

    if content_sha256 != rope_sha256(buffer.rope()) {
        return Ok(UndoLoadResult::HashMismatch);
    }

    let wire: UndoWirePayload =
        decompress_and_deserialize(&bytes[UNDOFILE_HEADER_LEN..], uncompressed_len, LIMITS)?;
    let snapshot = wire.into_snapshot()?;
    buffer
        .restore_undo_history(snapshot)
        .map_err(|e| PersistenceError::Deserialize(e.to_string()))?;

    Ok(UndoLoadResult::Loaded)
}
