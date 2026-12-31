//! What a file held when a review of it opened, and saving over it only
//! while it still holds that (decision 0039).

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use ropey::Rope;
use thiserror::Error;

use crate::buffer::{Buffer, FileIdentity};
use crate::disk_stamp::DiskStamp;
use crate::io::{self, IoError};
use crate::no_links::{self, Folder};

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
    #[error("is read-only")]
    ReadOnly,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskBase {
    held: DiskStamp,
    /// Whether the buffer holds less than the file.
    partial: bool,
    /// Whether the user made the buffer read-only.
    readonly: bool,
}

/// A text that is now on disk, for the buffer that holds the same text.
#[derive(Clone, Copy, Debug)]
#[must_use = "until the buffer knows, it counts as changed on disk"]
pub struct Saved {
    identity: Option<FileIdentity>,
    stamp: DiskStamp,
}

impl Saved {
    /// Marks `buffer`, which holds the text that was saved, as saved.
    pub fn mark(self, buffer: &mut Buffer) {
        buffer.set_file_identity(self.identity);
        buffer.set_disk_stamp(self.stamp);
        buffer.mark_saved();
    }
}

impl DiskBase {
    /// What the file of `buffer` held when it was last read or written.
    #[must_use]
    pub const fn of(buffer: &Buffer) -> Self {
        let partial = buffer.truncated()
            || buffer.encoding_lossy()
            || buffer.binary_guard()
            || buffer.large_file_guard();
        Self {
            held: buffer.disk_stamp(),
            partial,
            readonly: buffer.readonly() && !partial,
        }
    }

    /// Checks that `path`, which had no links in it, still holds this base
    /// and may be written.
    ///
    /// # Errors
    /// What is different now, or why the file can't be saved at all.
    pub fn check(&self, path: &Path) -> Result<(), DiskBaseError> {
        if self.partial {
            return Err(DiskBaseError::Partial);
        }
        if no_links::has_links(path) {
            return Err(DiskBaseError::Linked);
        }
        self.check_held(path)
    }

    /// [`Self::check`] of what is at `path`, whose folder has no links.
    fn check_held(&self, path: &Path) -> Result<(), DiskBaseError> {
        let gone = self.held == DiskStamp::Absent;
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound && gone => return Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(DiskBaseError::Deleted),
            Err(e) => return Err(e.into()),
            Ok(meta) if meta.is_symlink() => return Err(DiskBaseError::Linked),
            Ok(_) if gone => return Err(DiskBaseError::Created),
            // Opening a pipe would wait forever.
            Ok(meta) if !meta.is_file() => return Err(DiskBaseError::NotAFile),
            // A save replaces the file, so the system would not refuse it.
            Ok(meta) if self.readonly || meta.permissions().readonly() => {
                return Err(DiskBaseError::ReadOnly);
            }
            Ok(_) => {}
        }
        if self.held != DiskStamp::Unknown && self.held.is_at(path) {
            Ok(())
        } else {
            Err(DiskBaseError::Changed)
        }
    }

    /// Saves `text` to `path` as the file of `buffer`, with its missing
    /// folders, unless `path` no longer holds this base. `buffer` stays as it
    /// is: [`Saved::mark`] it once it holds `text`.
    ///
    /// The folder is opened once, without following links, and everything
    /// happens in it: a link put in its place meanwhile changes nothing. The
    /// last check comes right before the rename that puts the new file
    /// in place. A new file never replaces one. For an existing file, no
    /// portable call compares and replaces in one step, so a write that
    /// lands between those two calls is still lost.
    ///
    /// # Errors
    /// As [`Self::check`]; nothing at `path` changed then.
    pub fn save(&self, buffer: &Buffer, text: &str, path: &Path) -> Result<Saved, DiskBaseError> {
        self.check(path)?;
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(DiskBaseError::NotAFile);
        };
        let folder = Folder::make(folder)?.ok_or(DiskBaseError::Linked)?;
        let path = &folder.join(name);
        let mut file = Buffer::from_rope(Rope::from_str(text));
        file.set_has_bom(buffer.has_bom());
        file.set_line_ending(buffer.line_ending());
        let (temp, stamp) = io::write_temp(&file, file.rope(), path)?;
        self.check_held(path)?;
        let file = if self.held == DiskStamp::Absent {
            temp.persist_noclobber(path)
                .map_err(|e| match e.error.kind() {
                    ErrorKind::AlreadyExists => DiskBaseError::Created,
                    _ => IoError::Persist(e.error).into(),
                })?
        } else {
            temp.persist(path).map_err(|e| IoError::Persist(e.error))?
        };
        Ok(Saved {
            identity: file
                .metadata()
                .ok()
                .and_then(|meta| io::identity_from_metadata(&meta)),
            stamp,
        })
    }
}

#[cfg(test)]
#[path = "disk_base_tests.rs"]
mod tests;
