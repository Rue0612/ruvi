//! A review of a file the change deletes (decision 0029): one hunk with all
//! of its text, which nobody can edit, and a last look at the file before it
//! goes.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Instant;

use thiserror::Error;

use super::{HunkDecision, ReviewFile, ReviewHunk};
use crate::buffer::Buffer;
use crate::diff::{DiffHunk, DiffHunkKind};
use crate::disk_stamp::DiskStamp;
use crate::git_ignored::is_ignored;
use crate::no_links;

/// The deletion of a file, as it was when it was proposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deletion {
    /// Every byte the file held.
    held: DiskStamp,
    /// Whether the review shows all of it as it is.
    whole: bool,
    /// Whether the file is gone: this review deleted it.
    pub done: bool,
}

/// Why a file may not be deleted. Each message follows the file's name.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum DeletionError {
    #[error("changed on disk")]
    Changed,
    #[error("was already deleted")]
    Gone,
    #[error("is no longer a regular file")]
    NotAFile,
    #[error("is now behind a link")]
    Linked,
    #[error("can't be shown whole (binary, not UTF-8 or too large)")]
    Partial,
    #[error("is ignored by Git, so Git has no copy of it")]
    Ignored,
    #[error("can't be checked against Git's ignore rules")]
    UnknownToGit,
}

impl Deletion {
    /// Checks that `path`, which had no links in it, still holds what the
    /// review showed, and that Git doesn't ignore it. Git is not waited for
    /// after `deadline`.
    ///
    /// # Errors
    /// Why the file has to stay.
    pub fn check(&self, path: &Path, deadline: Instant) -> Result<(), DeletionError> {
        if !self.whole {
            return Err(DeletionError::Partial);
        }
        // Git can take a while, so the file itself is looked at after it.
        let ignored = is_ignored(path, deadline);
        if no_links::has_links(path) {
            return Err(DeletionError::Linked);
        }
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(DeletionError::Gone),
            Ok(meta) if !meta.is_file() => return Err(DeletionError::NotAFile),
            _ => {}
        }
        if self.held == DiskStamp::Unknown || !self.held.is_at(path) {
            return Err(DeletionError::Changed);
        }
        match ignored {
            Some(false) => Ok(()),
            Some(true) => Err(DeletionError::Ignored),
            None => Err(DeletionError::UnknownToGit),
        }
    }
}

impl ReviewFile {
    /// The deletion of the file `buffer` was just loaded from with
    /// [`crate::io::load_file`]. Also an empty file has a hunk, so that it
    /// is asked about.
    #[must_use]
    pub fn deletion_of(path: PathBuf, buffer: &Buffer) -> Self {
        let mut file = Self::whole_deletion(path, &buffer.rope().to_string());
        file.deletion = Some(Deletion {
            held: buffer.disk_stamp(),
            whole: !(buffer.truncated() || buffer.encoding_lossy() || buffer.binary_guard()),
            done: false,
        });
        file
    }

    /// The deletion of a file that holds `text` in a pull request, and that
    /// the user's folder may not have.
    #[must_use]
    pub fn deletion_from(path: PathBuf, text: &str) -> Self {
        let mut file = Self::whole_deletion(path, text);
        file.deletion = Some(Deletion {
            // No file is this one, so none can be deleted for it.
            held: DiskStamp::Unknown,
            whole: true,
            done: false,
        });
        file.given_base = true;
        file
    }

    fn whole_deletion(path: PathBuf, text: &str) -> Self {
        let mut file = Self::from_texts(path, None, None, text, "");
        file.hunks = vec![ReviewHunk {
            diff: DiffHunk {
                old_start: 0,
                old_count: file.before_lines.len(),
                new_start: 0,
                new_count: 0,
                kind: DiffHunkKind::Delete,
            },
            decision: HunkDecision::Pending,
        }];
        file
    }

    /// Whether the change deletes this file.
    #[must_use]
    pub const fn deletes(&self) -> bool {
        self.deletion.is_some()
    }

    /// Whether the user accepted that this file goes from their folder, and it
    /// is still there.
    #[must_use]
    pub fn is_going(&self) -> bool {
        let there = self.deletion.is_some_and(|deletion| !deletion.done);
        there && !self.given_base && self.hunk_counts().0 > 0
    }
}

#[cfg(test)]
#[path = "review_delete_tests.rs"]
mod tests;
