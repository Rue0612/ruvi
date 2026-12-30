//! Reading a file of a folder only because it is there, such as the one
//! selected in a list.

use std::io::{self, ErrorKind, Read as _};
use std::path::Path;

use super::real_path;
use crate::no_links;

/// Bytes read between two looks at whether to go on.
const CHUNK: usize = 64 * 1024;

/// Why [`read_inside`] read nothing.
#[derive(Debug, thiserror::Error)]
pub enum NotRead {
    /// It isn't in the folder, or a link in it leads out.
    #[error("it is outside the folder")]
    Outside,
    /// A folder, a pipe, a device or a socket.
    #[error("it is not a plain file")]
    NotPlain,
    /// It has more bytes than asked for.
    #[error("it is too large")]
    TooLarge,
    /// The caller said to stop.
    #[error("stopped")]
    Stopped,
    /// What the system says.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Reads the plain file at `path` when it is in the folder `root`, also after
/// its links are followed, and has at most `most` bytes. A link that is put in
/// the way meanwhile is not followed, and what is no plain file is not opened.
/// `go_on` is asked between two pieces of the file.
///
/// # Errors
/// Why there is nothing to show.
pub fn read_inside(
    root: &Path,
    path: &Path,
    most: u64,
    go_on: &dyn Fn() -> bool,
) -> Result<Vec<u8>, NotRead> {
    let real = real_path(path);
    if !real.starts_with(real_path(root)) {
        return Err(NotRead::Outside);
    }
    let (found, meta) = no_links::find(&real)?.ok_or(NotRead::Outside)?;
    if !meta.is_file() {
        return Err(NotRead::NotPlain);
    }
    if meta.len() > most {
        return Err(NotRead::TooLarge);
    }
    let mut file = no_links::reopen(found, &real)?;
    let mut bytes = Vec::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        if !go_on() {
            return Err(NotRead::Stopped);
        }
        let read = match file.read(&mut chunk) {
            Ok(0) => return Ok(bytes),
            Ok(read) => read,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
        };
        bytes.extend_from_slice(&chunk[..read]);
        // Some files of the system say that they are empty and have no end.
        if bytes.len() as u64 > most {
            return Err(NotRead::TooLarge);
        }
    }
}

#[cfg(test)]
#[path = "inside_tests.rs"]
mod tests;
