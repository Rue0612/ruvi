//! Moving files to the user's trash, where they can be taken back
//! (decision 0078).
//!
//! A file is only ever renamed into the trash: never copied, never deleted.
//! So it is in one place or the other, and what can't be moved stays where it
//! was, with the reason.

use std::io;
use std::path::Path;

#[cfg(all(unix, not(target_os = "macos")))]
mod freedesktop;

/// Why a file stayed where it was.
#[derive(Debug, thiserror::Error)]
pub enum TrashError {
    /// Such as `/`, or a path that ends in `..`.
    #[error("the path does not end in a name")]
    NoName,
    #[error("it can't be found: {0}")]
    Missing(#[source] io::Error),
    /// Neither `XDG_DATA_HOME` nor `HOME` leads to a folder.
    #[error("your home folder is not known")]
    NoHome,
    #[error("the trash folder can't be used: {0}")]
    Folder(#[source] io::Error),
    #[error("it is on another disk, which has no trash you can use: {0}")]
    OtherDisk(#[source] io::Error),
    #[error("the time is not known: {0}")]
    Clock(#[source] io::Error),
    #[error("it can't be moved: {0}")]
    Move(#[source] io::Error),
    #[error("Ruvi can't use the trash of this system yet")]
    Unsupported,
}

/// Moves the file, folder or link at `path` to the trash. Of a link, the link
/// goes and its target stays.
///
/// # Errors
/// What could not be done. The file is then still at `path`.
pub fn move_to_trash(path: &Path) -> Result<(), TrashError> {
    #[cfg(all(unix, not(target_os = "macos")))]
    return freedesktop::move_to_trash(path);
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = path;
        Err(TrashError::Unsupported)
    }
}
