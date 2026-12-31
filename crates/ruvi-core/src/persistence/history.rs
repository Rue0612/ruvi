//! Which histories stay on disk, and for how long (decision 0049).
//!
//! `state.bin` holds the entries and `history.bin` when each was last used,
//! so that the format of `state.bin` did not change.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::limits::{Limits, read_saved};
use super::{
    PersistencePaths, PersistentState, decode_standard_framed, encode_framed, write_secure_atomic,
};

/// 8-byte magic header identifying the file of last uses.
const AGES_MAGIC: [u8; 8] = *b"RUVIHIST";
/// Current binary format version of `history.bin`.
const AGES_FORMAT_VERSION: u32 = 1;
/// Maximum permitted uncompressed payload size (`16 MiB`).
const MAX_AGES_BYTES: usize = 16 * 1024 * 1024;
/// What may be read from `history.bin`, whose lists are all short.
const LIMITS: Limits = Limits {
    payload: MAX_AGES_BYTES,
    structure: 1024 * 1024,
};
/// Extension of the files of the undo folder.
pub const UNDO_EXTENSION: &str = "undo";

/// How long each history is kept after its last use; `None` keeps none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keep {
    /// `:` command lines.
    pub commands: Option<Duration>,
    /// Search patterns.
    pub search: Option<Duration>,
    /// Names of used files.
    pub files: Option<Duration>,
    /// Marks `A` to `Z` and `0` to `9`.
    pub marks: Option<Duration>,
    /// Where the cursor was in each file.
    pub cursors: Option<Duration>,
    /// Undo history of each file.
    pub undo: Option<Duration>,
    /// Breakpoints of each project.
    pub breakpoints: Option<Duration>,
}

/// When each entry of `state.bin` was last used, in Unix seconds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ages {
    commands: BTreeMap<String, u64>,
    search: BTreeMap<String, u64>,
    files: BTreeMap<PathBuf, u64>,
    marks: BTreeMap<char, u64>,
    cursors: BTreeMap<PathBuf, u64>,
}

/// What is on disk: the entries and their ages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    /// The entries, as in `state.bin`.
    pub state: PersistentState,
    ages: Ages,
}

impl Stored {
    /// Reads what is on disk. A file that is absent or unreadable is empty.
    #[must_use]
    pub fn read(paths: &PersistencePaths) -> Self {
        let ages = read_saved(&paths.ages_file, LIMITS)
            .ok()
            .and_then(|bytes| {
                decode_standard_framed(&bytes, &AGES_MAGIC, AGES_FORMAT_VERSION, LIMITS).ok()
            })
            .unwrap_or_default();
        Self {
            state: PersistentState::load(&paths.state_file).unwrap_or_default(),
            ages,
        }
    }

    /// What of `state` may be written at `now`. An entry is as old as it was
    /// in `self`, unless it is new, changed, or its file is in `used`.
    #[must_use]
    pub fn keeping(
        &self,
        state: &PersistentState,
        used: &BTreeSet<PathBuf>,
        keep: &Keep,
        now: u64,
    ) -> Self {
        let mut next = Self::default();
        let before = &self.state;
        let ages = &self.ages;

        (next.state.command_history, next.ages.commands) = lines(
            &state.command_history,
            &before.command_history,
            &ages.commands,
            keep.commands,
            now,
        );
        (next.state.search_history, next.ages.search) = lines(
            &state.search_history,
            &before.search_history,
            &ages.search,
            keep.search,
            now,
        );
        for path in &state.mru_files {
            let fresh = used.contains(path) || !before.mru_files.contains(path);
            if let Some(age) = age(keep.files, fresh, ages.files.get(path), now) {
                next.state.mru_files.push(path.clone());
                next.ages.files.insert(path.clone(), age);
            }
        }
        for (&name, mark) in &state.global_marks {
            let fresh = before.global_marks.get(&name) != Some(mark);
            if let Some(age) = age(keep.marks, fresh, ages.marks.get(&name), now) {
                next.state.global_marks.insert(name, mark.clone());
                next.ages.marks.insert(name, age);
            }
        }
        for (path, &cursor) in &state.last_cursors {
            let fresh = used.contains(path) || before.last_cursors.get(path) != Some(&cursor);
            if let Some(age) = age(keep.cursors, fresh, ages.cursors.get(path), now) {
                next.state.last_cursors.insert(path.clone(), cursor);
                next.ages.cursors.insert(path.clone(), age);
            }
        }
        next
    }

    /// Makes the disk hold `self`, removing a file that would be empty. Only
    /// the file that differs from `disk` is written.
    pub fn write(
        &self,
        paths: &PersistencePaths,
        disk: &Self,
    ) -> Result<(), super::PersistenceError> {
        if self.state == PersistentState::default() {
            remove(&paths.state_file)?;
        } else if self.state != disk.state {
            self.state.save(&paths.state_file)?;
        }
        if self.ages == Ages::default() {
            remove(&paths.ages_file)?;
        } else if self.ages != disk.ages {
            let encoded = encode_framed(
                &AGES_MAGIC,
                AGES_FORMAT_VERSION,
                MAX_AGES_BYTES,
                &[],
                &self.ages,
            )?;
            write_secure_atomic(&paths.ages_file, &encoded)?;
        }
        Ok(())
    }
}

/// The age an entry is written with, or `None` when it is not written.
fn age(keep: Option<Duration>, fresh: bool, before: Option<&u64>, now: u64) -> Option<u64> {
    let keep = keep?;
    let used = match before {
        Some(&used) if !fresh => used,
        _ => now,
    };
    (now.saturating_sub(used) < keep.as_secs()).then_some(used)
}

/// [`age`] over a history of typed lines: a line is fresh when it is there
/// more often than before.
fn lines(
    history: &[String],
    before: &[String],
    ages: &BTreeMap<String, u64>,
    keep: Option<Duration>,
    now: u64,
) -> (Vec<String>, BTreeMap<String, u64>) {
    let count = |list: &[String], line: &str| list.iter().filter(|other| *other == line).count();
    let mut kept = Vec::new();
    let mut kept_ages = BTreeMap::new();
    for line in history {
        let fresh = count(history, line) > count(before, line);
        if let Some(age) = age(keep, fresh, ages.get(line), now) {
            kept.push(line.clone());
            kept_ages.insert(line.clone(), age);
        }
    }
    (kept, kept_ages)
}

pub(super) fn remove(path: &Path) -> Result<(), super::PersistenceError> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

/// Removes the files of `dir` with this `extension` that were not written for
/// `keep`, or all of them when `keep` is `None`. Other files are left alone.
///
/// # Errors
/// When the folder can't be read or a file can't be removed.
pub fn prune_files(
    dir: &Path,
    extension: &str,
    keep: Option<Duration>,
    now: SystemTime,
) -> Result<(), super::PersistenceError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != extension) {
            continue;
        }
        let expired = match keep {
            None => true,
            Some(keep) => {
                let written = entry.metadata()?.modified()?;
                now.duration_since(written).is_ok_and(|age| age >= keep)
            }
        };
        if expired {
            remove(&path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
