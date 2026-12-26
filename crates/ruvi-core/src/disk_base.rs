//! What a file held when a review of it opened, and saving over it only
//! while it still holds that (decision 0039).

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use ropey::Rope;
use thiserror::Error;

use crate::buffer::{Buffer, LineEnding};
use crate::io::{self, IoError};

/// Why a file may not be saved over its [`DiskBase`]. Each message follows
/// the file's name.
#[derive(Debug, Error)]
pub enum DiskBaseError {
    #[error("changed on disk")]
    Changed,
    #[error("was deleted on disk")]
    Deleted,
    #[error("was created on disk")]
    Created,
    #[error("is no longer a regular file")]
    NotAFile,
    #[error("is now behind a link")]
    Linked,
    /// Ruvi did not read every byte as text, so saving would lose some.
    #[error("can't be saved without losing data (binary, not UTF-8 or too large)")]
    Partial,
    #[error("can't be read or written ({0})")]
    Io(#[from] IoError),
}

impl From<std::io::Error> for DiskBaseError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.into())
    }
}

/// What a path held on disk at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskBase {
    /// `None` when there was no file.
    contents: Option<Contents>,
    /// Whether the buffer holds less than the file.
    partial: bool,
}

/// With [`DiskBase::partial`] unset, these give back every byte.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Contents {
    text: Rope,
    has_bom: bool,
    line_ending: LineEnding,
}

impl DiskBase {
    /// The base of the file `buffer` was just loaded from with
    /// [`io::load_file`].
    #[must_use]
    pub fn of(buffer: &Buffer) -> Self {
        Self {
            contents: buffer.file_identity().is_some().then(|| Contents {
                text: buffer.rope().clone(),
                has_bom: buffer.has_bom(),
                line_ending: buffer.line_ending(),
            }),
            partial: buffer.readonly(),
        }
    }

    /// Checks that `path`, which had no links in it, still holds this base.
    ///
    /// # Errors
    /// What is different now, or why the file can't be saved at all.
    pub fn check(&self, path: &Path) -> Result<(), DiskBaseError> {
        if self.partial {
            return Err(DiskBaseError::Partial);
        }
        if path.ancestors().any(Path::is_symlink) {
            return Err(DiskBaseError::Linked);
        }
        match (fs::symlink_metadata(path), &self.contents) {
            (Err(e), None) if e.kind() == ErrorKind::NotFound => return Ok(()),
            (Err(e), Some(_)) if e.kind() == ErrorKind::NotFound => {
                return Err(DiskBaseError::Deleted);
            }
            (Err(e), _) => return Err(e.into()),
            (Ok(_), None) => return Err(DiskBaseError::Created),
            // Opening a pipe would wait forever.
            (Ok(meta), Some(_)) if !meta.is_file() => return Err(DiskBaseError::NotAFile),
            (Ok(_), Some(_)) => {}
        }
        if Self::of(&io::load_file(path)?) == *self {
            Ok(())
        } else {
            Err(DiskBaseError::Changed)
        }
    }

    /// Saves `buffer` to `path`, with its missing folders, unless `path` no
    /// longer holds this base.
    ///
    /// The last check comes right before the rename that puts the new file
    /// in place. A new file never replaces one. For an existing file, no
    /// portable call compares and replaces in one step, so a write that
    /// lands between those two calls is still lost.
    ///
    /// # Errors
    /// As [`Self::check`]; nothing at `path` changed then.
    pub fn save(&self, buffer: &mut Buffer, path: &Path) -> Result<(), DiskBaseError> {
        self.check(path)?;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let (temp, stamp) = io::write_temp(buffer, path)?;
        self.check(path)?;
        if self.contents.is_some() {
            temp.persist(path).map_err(IoError::from)?;
        } else {
            temp.persist_noclobber(path)
                .map_err(|e| match e.error.kind() {
                    ErrorKind::AlreadyExists => DiskBaseError::Created,
                    _ => IoError::from(e).into(),
                })?;
        }
        io::mark_written(buffer, path, stamp)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "disk_base_tests.rs"]
mod tests;
