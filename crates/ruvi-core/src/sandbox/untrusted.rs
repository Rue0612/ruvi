//! Reading files that a plugin or a repository may have written.

use std::fs::File;
use std::io::{self, ErrorKind, Read as _};
use std::path::Path;

/// Whether a link may be the last name of a path.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LastLink {
    Follow,
    Refuse,
}

/// Opens `path` to read it when it is a plain file. Opening anything else,
/// such as a pipe, could block.
///
/// # Errors
/// What the system says, or [`ErrorKind::InvalidInput`] for anything else.
pub fn open_plain(path: &Path, last: LastLink) -> io::Result<File> {
    let not_plain = || io::Error::new(ErrorKind::InvalidInput, "not a plain file");
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        let mut flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        flags.set(OFlags::NOFOLLOW, last == LastLink::Refuse);
        File::from(open(path, flags, Mode::empty())?)
    };
    #[cfg(not(unix))]
    let file = {
        let link = std::fs::symlink_metadata(path)?.is_symlink();
        if link && last == LastLink::Refuse {
            return Err(not_plain());
        }
        File::open(path)?
    };
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(not_plain())
    }
}

/// Reads a plain file of at most `most` bytes, also through a link. A project
/// can hold one that never ends, such as a pipe or a link to a device, so this
/// is how to read a file that Ruvi looks for by itself.
///
/// # Errors
/// What the system says, [`ErrorKind::InvalidInput`] when it isn't a plain
/// file, or [`ErrorKind::FileTooLarge`].
pub fn read_small(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    read_at_most(open_plain(path, LastLink::Follow)?, most)
}

fn read_at_most(file: File, most: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    // Some files of the system say that they are empty and have no end.
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

/// Maximum length of a short untrusted text file (longer than any path).
pub(crate) const MAX_UNTRUSTED_BYTES: u64 = 8 * 1024;

/// Reads a short text file, never through a link.
pub(super) fn read_untrusted(path: &Path) -> Option<String> {
    let file = open_plain(path, LastLink::Refuse).ok()?;
    String::from_utf8(read_at_most(file, MAX_UNTRUSTED_BYTES).ok()?).ok()
}
