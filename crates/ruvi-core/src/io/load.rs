//! Opening a file for a buffer, without following a link that is put in its
//! path meanwhile.

use std::fs::File;
use std::io::{self, ErrorKind};
use std::path::Path;

use super::{IoError, names_folder, read_open};
use crate::buffer::Buffer;
use crate::disk_stamp::DiskStamp;
use crate::no_links;
use crate::sandbox::{real_path, through_process};

/// Loads a file from `path`: `[New]` file, BOM, CRLF, lossy UTF-8, NUL/binary,
/// and 10 MiB / 10 KiB safety guards. A link that is put in the path meanwhile
/// is not followed.
pub fn load_file(path: &Path) -> Result<Buffer, IoError> {
    let real = real_path(path);
    if through_process(&real) {
        return load_opened(File::open(&real), &real, path);
    }
    // Looks without opening: a pipe's writer would notice.
    match no_links::find(&real) {
        Ok(Some((_, meta))) if meta.is_file() && names_folder(path) => {
            Err(io::Error::from(ErrorKind::NotADirectory).into())
        }
        Ok(Some((found, meta))) if !meta.is_file() && !meta.is_dir() => {
            load_opened(no_links::reopen(found, &real), &real, path)
        }
        _ => load_checked(&real, path),
    }
}

/// Loads what is no plain file on the disk, such as a pipe. `real` is its path
/// from [`real_path`], and `path` the one to show.
fn load_opened(file: io::Result<File>, real: &Path, path: &Path) -> Result<Buffer, IoError> {
    let mut buf = match file {
        Ok(file) => {
            let meta = file.metadata()?;
            if meta.is_dir() {
                return Err(IoError::IsDirectory(path.to_path_buf()));
            }
            read_open(file, &meta, path)?
        }
        Err(e) if e.kind() == ErrorKind::NotFound => new_file(path),
        Err(e) => return Err(e.into()),
    };
    buf.set_real_path(real);
    Ok(buf)
}

/// Loads the file at `real`, a path that Ruvi already resolved, as
/// [`load_file`] does. What a link leads to is never read.
///
/// # Errors
/// [`IoError::Moved`] when a link is in the path now, and those of
/// [`load_file`].
pub fn load_real_file(real: &Path) -> Result<Buffer, IoError> {
    load_checked(real, real)
}

/// Loads the plain file at `real`. `path` is the one to show.
fn load_checked(real: &Path, path: &Path) -> Result<Buffer, IoError> {
    let mut buf = match no_links::open_file(real) {
        Ok(Some(file)) => {
            let meta = file.metadata()?;
            if meta.is_dir() {
                return Err(IoError::IsDirectory(path.to_path_buf()));
            }
            if !meta.is_file() {
                return Err(io::Error::new(ErrorKind::InvalidInput, "not a regular file").into());
            }
            read_open(file, &meta, path)?
        }
        Ok(None) => return Err(behind_link(real)),
        Err(e) if e.kind() == ErrorKind::NotFound => new_file(path),
        Err(e) if e.kind() == ErrorKind::IsADirectory || is_folder(real) => {
            return Err(IoError::IsDirectory(path.to_path_buf()));
        }
        Err(e) => return Err(e.into()),
    };
    buf.set_real_path(real);
    Ok(buf)
}

/// Whether a folder is at `real`: Windows only says that it can't be opened.
fn is_folder(real: &Path) -> bool {
    let found = no_links::find(real);
    matches!(found, Ok(Some((_, meta))) if meta.is_dir())
}

/// Why `path` can't be opened without following a link.
pub(super) fn behind_link(path: &Path) -> IoError {
    if !no_links::has_links(path) {
        return io::Error::from(ErrorKind::NotADirectory).into();
    }
    let now = real_path(path);
    if now == path {
        return io::Error::other("too many levels of symbolic links").into();
    }
    IoError::Moved(path.to_path_buf(), now)
}

/// The empty buffer of a file that doesn't exist yet.
fn new_file(path: &Path) -> Buffer {
    let mut buf = Buffer::new();
    buf.set_path(Some(path.to_path_buf()));
    buf.set_file_identity(None);
    buf.set_disk_stamp(DiskStamp::Absent);
    buf.set_readonly(false);
    buf.mark_saved();
    buf
}
