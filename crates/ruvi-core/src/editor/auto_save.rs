//! Saving a file without the user's word (`auto_save`, decision 0157).
//!
//! It writes only the user's own changes, over a file that still holds what
//! was last read or written there. Everything `:w` would ask about, and what
//! it does without asking but that nobody asked for here, is left to the user.

use thiserror::Error;

use super::*;

/// Why Ruvi left a file for the user to save.
#[derive(Debug, Error)]
pub enum LeftUnsaved {
    /// It never was on disk, or somebody deleted it.
    #[error("it is not on disk")]
    NotOnDisk,
    /// Somebody wrote to it, or a link leads its path elsewhere now.
    #[error("it changed on disk")]
    ChangedOnDisk,
    /// See [`Buffer::is_held`].
    #[error("not all its changes are yours")]
    Held,
    /// In the buffer or on the disk.
    #[error("it is read-only")]
    ReadOnly,
    /// The save failed.
    #[error("{0}")]
    Io(#[from] IoError),
}

impl EditorState {
    /// Saves buffer `id`, which has unsaved changes, by itself.
    ///
    /// # Errors
    /// Why it was left to the user; nothing changed then.
    pub fn auto_save(&mut self, id: BufferId) -> Result<(), LeftUnsaved> {
        let buffer = self.buffer(id).ok_or(IoError::NoFileName)?;
        if buffer.is_held() {
            return Err(LeftUnsaved::Held);
        }
        let real = buffer.real_path().ok_or(LeftUnsaved::NotOnDisk)?;
        let Ok(on_disk) = std::fs::metadata(real) else {
            return Err(LeftUnsaved::NotOnDisk);
        };
        // A save replaces the file, so the system alone would not refuse it.
        if buffer.readonly() || on_disk.permissions().readonly() {
            return Err(LeftUnsaved::ReadOnly);
        }
        if !buffer.is_file_unchanged() {
            return Err(LeftUnsaved::ChangedOnDisk);
        }
        let cursor = (self.active_buffer_id() == id).then(|| self.cursor());
        match self.write_buffer(id, None, false, io::WriteAs::ByItself(cursor)) {
            Ok(_) => Ok(()),
            Err(IoError::ChangedOnDisk(_)) => Err(LeftUnsaved::ChangedOnDisk),
            Err(err) => Err(err.into()),
        }
    }
}

#[cfg(test)]
#[path = "auto_save_tests.rs"]
mod tests;
