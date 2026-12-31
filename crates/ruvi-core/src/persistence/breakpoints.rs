//! The breakpoints of one project (`<data_dir>/breakpoints/<project>.bin`),
//! kept only when `[history.breakpoints]` is on (decision 0049).
//!
//! A condition and a message run as code inside the debugger, and other
//! programs of the user can write this file. So those that have one come back
//! waiting ([`Breakpoint::waiting`]): off until the user says yes to them.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::limits::{Limits, read_saved};
use super::{
    PersistenceError, PersistencePaths, decode_standard_framed, encode_framed,
    normalize_persistence_path, path_hash_hex, write_secure_atomic,
};
use crate::breakpoints::{Breakpoint, Breakpoints, is_hit_count};
use crate::editor::PlacedBreakpoint;
use crate::visible_text::visible_text;

const MAGIC: [u8; 8] = *b"RUVIBRKP";
const FORMAT_VERSION: u32 = 1;
const LIMITS: Limits = Limits {
    payload: 1024 * 1024,
    structure: 1024 * 1024,
};
/// Extension of the files of the folder.
pub const BREAKPOINTS_EXTENSION: &str = "bin";

#[derive(Debug, Serialize, Deserialize)]
struct Saved {
    path: PathBuf,
    row: usize,
    condition: Option<String>,
    hits: Option<String>,
    message: Option<String>,
}

impl Saved {
    /// The breakpoint, `None` when Ruvi's form can't have made it.
    fn breakpoint(self) -> Option<Breakpoint> {
        let texts = [&self.condition, &self.message];
        let texts = texts.into_iter().flatten();
        let whole = |text: &String| !text.trim().is_empty() && visible_text(text) == **text;
        let valid = self.hits.as_deref().is_none_or(is_hit_count) && texts.clone().all(whole);
        let waiting = texts.count() > 0;
        valid.then_some(Breakpoint {
            condition: self.condition,
            hits: self.hits,
            message: self.message,
            waiting,
        })
    }
}

fn file_of(paths: &PersistencePaths, project: &Path) -> PathBuf {
    let name = path_hash_hex(project);
    let dir = &paths.breakpoints_dir;
    dir.join(name).with_extension(BREAKPOINTS_EXTENSION)
}

/// Reads the breakpoints saved for the folder `project`, by file. Those that
/// run code are waiting.
///
/// # Errors
/// When the file is damaged or can't be read. No file is no breakpoints.
pub fn load_breakpoints(
    paths: &PersistencePaths,
    project: &Path,
) -> Result<BTreeMap<PathBuf, Breakpoints>, PersistenceError> {
    let bytes = match read_saved(&file_of(paths, project), LIMITS) {
        Err(PersistenceError::Io(err)) if err.kind() == ErrorKind::NotFound => {
            return Ok(BTreeMap::new());
        }
        read => read?,
    };
    let saved: Vec<Saved> = decode_standard_framed(&bytes, &MAGIC, FORMAT_VERSION, LIMITS)?;
    let mut files: BTreeMap<PathBuf, Breakpoints> = BTreeMap::new();
    for mut saved in saved {
        let (path, row) = (std::mem::take(&mut saved.path), saved.row);
        if let Some(breakpoint) = saved.breakpoint() {
            files.entry(path).or_default().set(row, breakpoint);
        }
    }
    Ok(files)
}

/// Saves `breakpoints` as those of the folder `project`, and removes its file
/// when there are none.
///
/// # Errors
/// When the file can't be written.
pub fn save_breakpoints(
    paths: &PersistencePaths,
    project: &Path,
    breakpoints: &[PlacedBreakpoint<'_>],
) -> Result<(), PersistenceError> {
    let file = file_of(paths, project);
    // A path that is not UTF-8 can't be written in this format.
    let named = breakpoints.iter().filter(|p| p.path.to_str().is_some());
    let saved = named.map(|placed| {
        let point = placed.breakpoint.clone();
        Saved {
            path: normalize_persistence_path(placed.path),
            row: placed.row,
            condition: point.condition,
            hits: point.hits,
            message: point.message,
        }
    });
    let saved: Vec<Saved> = saved.collect();
    if saved.is_empty() {
        return super::history::remove(&file);
    }
    let encoded = encode_framed(&MAGIC, FORMAT_VERSION, LIMITS.payload, &[], &saved)?;
    write_secure_atomic(&file, &encoded)?;
    Ok(())
}

#[cfg(test)]
#[path = "breakpoints_tests.rs"]
mod tests;
