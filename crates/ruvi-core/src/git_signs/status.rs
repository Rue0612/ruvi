//! Which files of a folder differ from Git, for the marks of the file tree.
//!
//! `git status` is not used: to see whether a file changed it runs the
//! filters the repository names. Instead Git only lists what it has, and each
//! file is hashed as it is on disk (`hash-object --no-filters`) and compared
//! with the index.

mod read;
mod worker;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) use worker::TreeStatus;

/// How a file differs, the most telling last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileState {
    /// Its changes are all in the index.
    Staged,
    /// New, and in the index.
    Added,
    /// Git doesn't track it and doesn't ignore it.
    Untracked,
    /// Changed since it was last staged.
    Modified,
    /// Gone from disk, still in the index.
    Deleted,
    /// Left unmerged.
    Conflict,
}

/// The files of a folder that differ, by their path from it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitStatus {
    files: BTreeMap<PathBuf, FileState>,
}

impl GitStatus {
    /// The state of the file at `path`.
    #[must_use]
    pub fn file(&self, path: &Path) -> Option<FileState> {
        self.files.get(path).copied()
    }

    /// The most telling state of the files in the folder at `path`.
    #[must_use]
    pub fn folder(&self, path: &Path) -> Option<FileState> {
        let inside = self.files.range(path.to_path_buf()..);
        let inside = inside.take_while(|(file, _)| file.starts_with(path));
        inside.map(|(_, state)| *state).max()
    }

    /// Records `state` for `file`, unless a more telling one is there.
    fn mark(&mut self, file: PathBuf, state: FileState) {
        let kept = self.files.entry(file).or_insert(state);
        *kept = (*kept).max(state);
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "status_tests.rs"]
mod tests;
