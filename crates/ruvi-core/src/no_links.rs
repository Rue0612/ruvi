//! Opening files and folders without following a link.
//!
//! A path is only a name: a plugin that may change one of its folders can put
//! a link there between a check and the use. So what Ruvi checked is opened
//! name by name, refusing links, and used through the open folder from then
//! on (decision 0070).

use std::fs::File;
use std::io;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::{Component, PathBuf};

/// The open file, where the system can open a path like this, and what it is.
pub(crate) type Opened = (Option<File>, std::fs::Metadata);

/// Finds what is at an absolute path one name at a time. `None` when a link
/// is in it.
#[cfg(target_os = "linux")]
pub(crate) fn find(real: &Path) -> io::Result<Option<Opened>> {
    let Some(file) = walk(real, false)? else {
        return Ok(None);
    };
    let meta = file.metadata()?;
    Ok((!meta.is_symlink()).then_some((Some(file), meta)))
}

/// Systems without the plugin sandbox: no plugin is confined there.
#[cfg(not(target_os = "linux"))]
pub(crate) fn find(real: &Path) -> io::Result<Option<Opened>> {
    let meta = std::fs::symlink_metadata(real)?;
    Ok((!has_links(real)).then_some((None, meta)))
}

/// Opens each name of `real` in the folder before it, without opening what
/// the last one is for reading. The last one can be the link itself. With
/// `make`, a missing name becomes a folder.
#[cfg(target_os = "linux")]
fn walk(real: &Path, make: bool) -> io::Result<Option<File>> {
    use rustix::fs::{CWD, Mode, OFlags, mkdirat, openat};
    use rustix::io::Errno;

    let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut names = real.components().peekable();
    if names.next() != Some(Component::RootDir) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut at = openat(CWD, "/", flags | OFlags::DIRECTORY, Mode::empty())?;
    while let Some(name) = names.next() {
        let Component::Normal(name) = name else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        // Without `DIRECTORY`, the last name can be a file, or the link itself.
        let kind = if names.peek().is_some() || make {
            OFlags::DIRECTORY
        } else {
            OFlags::empty()
        };
        let mut next = openat(&at, name, flags | kind, Mode::empty());
        if make && matches!(next, Err(Errno::NOENT)) {
            match mkdirat(&at, name, Mode::RWXU | Mode::RWXG | Mode::RWXO) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(err) => return Err(err.into()),
            }
            next = openat(&at, name, flags | kind, Mode::empty());
        }
        at = match next {
            Ok(next) => next,
            Err(Errno::NOTDIR | Errno::LOOP) => return Ok(None),
            Err(err) => return Err(err.into()),
        };
    }
    Ok(Some(File::from(at)))
}

/// A folder that stays the same one, whatever its path leads to later.
#[derive(Debug)]
pub(crate) struct Folder {
    #[cfg(target_os = "linux")]
    open: File,
    #[cfg(not(target_os = "linux"))]
    path: std::path::PathBuf,
}

impl Folder {
    /// Opens the folder at `real`, making what is missing. `None` when a link
    /// or a file is in the way.
    #[cfg(target_os = "linux")]
    pub(crate) fn make(real: &Path) -> io::Result<Option<Self>> {
        Ok(walk(real, true)?.map(|open| Self { open }))
    }

    /// Systems without the plugin sandbox: no plugin is confined there.
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn make(real: &Path) -> io::Result<Option<Self>> {
        if has_links(real) {
            return Ok(None);
        }
        std::fs::create_dir_all(real)?;
        Ok(Some(Self {
            path: real.to_path_buf(),
        }))
    }

    /// A path to `name` in this folder, for as long as this value lives.
    #[cfg(target_os = "linux")]
    pub(crate) fn join(&self, name: &std::ffi::OsStr) -> PathBuf {
        use std::os::fd::AsRawFd;
        // The system leads this name to the open folder, not to its path.
        let mut path = PathBuf::from("/proc/self/fd");
        path.push(self.open.as_raw_fd().to_string());
        path.push(name);
        path
    }

    /// A path to `name` in this folder.
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn join(&self, name: &std::ffi::OsStr) -> std::path::PathBuf {
        self.path.join(name)
    }
}

/// Opens the file at `real` for reading. `None` when a link is in the way.
/// Never waits, not even for a pipe: the caller checks what it got.
#[cfg(target_os = "linux")]
pub(crate) fn open_file(real: &Path) -> io::Result<Option<File>> {
    use rustix::fs::{Mode, OFlags, openat};
    use rustix::io::Errno;

    let (Some(folder), Some(name)) = (real.parent(), real.file_name()) else {
        return Err(io::ErrorKind::IsADirectory.into());
    };
    let Some(folder) = walk(folder, false)? else {
        return Ok(None);
    };
    let flags =
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    match openat(&folder, name, flags, Mode::empty()) {
        Ok(file) => Ok(Some(File::from(file))),
        // The folder can be a link that was just put there, or a file.
        Err(Errno::LOOP | Errno::NOTDIR) => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// Systems without the plugin sandbox: no plugin is confined there.
#[cfg(not(target_os = "linux"))]
pub(crate) fn open_file(real: &Path) -> io::Result<Option<File>> {
    if has_links(real) {
        return Ok(None);
    }
    // Opening a pipe would wait forever.
    if !std::fs::symlink_metadata(real)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    File::open(real).map(Some)
}

/// Whether a link is in `path` now.
pub(crate) fn has_links(path: &Path) -> bool {
    path.ancestors().any(Path::is_symlink)
}

#[cfg(all(test, target_os = "linux"))]
#[path = "no_links_tests.rs"]
mod tests;
