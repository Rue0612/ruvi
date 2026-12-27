//! Reading files that a plugin or a repository may have written.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

/// Whether a link may be the last name of a path.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LastLink {
    Follow,
    Refuse,
}

/// Opens `path` to read it when it is a plain file. Opening anything else,
/// such as a pipe, could block.
pub(crate) fn open_plain(path: &Path, last: LastLink) -> Option<File> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        let mut flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
        flags.set(OFlags::NOFOLLOW, last == LastLink::Refuse);
        File::from(open(path, flags, Mode::empty()).ok()?)
    };
    #[cfg(not(unix))]
    let file = {
        let link = std::fs::symlink_metadata(path).ok()?.is_symlink();
        if link && last == LastLink::Refuse {
            return None;
        }
        File::open(path).ok()?
    };
    file.metadata().ok()?.is_file().then_some(file)
}

/// Reads a short text file, never through a link.
pub(super) fn read_untrusted(path: &Path) -> Option<String> {
    /// Longer than any path.
    const MAX_LEN: u64 = 8 * 1024;
    let file = open_plain(path, LastLink::Refuse)?;
    let mut text = String::new();
    file.take(MAX_LEN + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MAX_LEN).then_some(text)
}
