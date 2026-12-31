//! Opening files and folders without following a link.
//!
//! A path is only a name: a plugin that may change one of its folders can put
//! a link there between a check and the use. So what Ruvi checked is opened
//! name by name, refusing links, and used through the open folder from then
//! on (decision 0070).

use std::fs::File;
use std::io;
#[cfg(feature = "treesitter")]
use std::io::Read as _;
#[cfg(target_os = "linux")]
use std::path::Component;
use std::path::{Path, PathBuf};

/// The open file, where the system can open a path like this, and what it is.
pub(crate) type Opened = (Option<File>, std::fs::Metadata);

/// Finds what is at an absolute path one name at a time. `None` when a link
/// is in it.
#[cfg(target_os = "linux")]
pub(crate) fn find(real: &Path) -> io::Result<Option<Opened>> {
    let Some(file) = walk(real, Last::Any)? else {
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

/// Opens for reading what [`find`] found at `real`, whatever is there by now.
#[cfg(target_os = "linux")]
pub(crate) fn reopen(found: Option<File>, real: &Path) -> io::Result<File> {
    use std::os::fd::AsRawFd;

    let found = found.ok_or(io::ErrorKind::NotFound)?;
    let open = format!("/proc/self/fd/{}", found.as_raw_fd());
    // Only a system without `/proc` lacks it, as in `Folder::join`.
    File::open(if Path::new(&open).exists() {
        Path::new(&open)
    } else {
        real
    })
}

/// Systems without the plugin sandbox: no plugin is confined there.
#[cfg(not(target_os = "linux"))]
pub(crate) fn reopen(_found: Option<File>, real: &Path) -> io::Result<File> {
    File::open(real)
}

/// Reads the plain file at `real`, of at most `most` bytes. `None` when there
/// is nothing.
///
/// # Errors
/// Why it can't be read, for the user.
#[cfg(feature = "treesitter")]
pub(crate) fn read_plain(real: &Path, most: u64) -> Result<Option<Vec<u8>>, String> {
    let found = match find(real) {
        Ok(found) => found,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.to_string()),
    };
    let (file, meta) = found.ok_or("a link or a file is where a folder should be")?;
    if !meta.is_file() {
        return Err("it is not a file".to_owned());
    }
    let file = reopen(file, real).map_err(|err| err.to_string())?;
    let mut bytes = Vec::new();
    let read = file.take(most + 1).read_to_end(&mut bytes);
    read.map_err(|err| err.to_string())?;
    if bytes.len() as u64 > most {
        return Err(format!("it is larger than {} KiB", most >> 10));
    }
    Ok(Some(bytes))
}

/// What the last name of a path has to be.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    Any,
    Folder,
    /// A folder, and so is each name before it that is missing.
    Made,
}

/// Opens each name of `real` in the folder before it, without opening what
/// the last one is for reading. The last one can be the link itself. With
/// [`Last::Made`], a missing name becomes a folder.
#[cfg(target_os = "linux")]
fn walk(real: &Path, last: Last) -> io::Result<Option<File>> {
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
        let kind = if names.peek().is_some() || last != Last::Any {
            OFlags::DIRECTORY
        } else {
            OFlags::empty()
        };
        let mut next = openat(&at, name, flags | kind, Mode::empty());
        if last == Last::Made && matches!(next, Err(Errno::NOENT)) {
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
    path: PathBuf,
}

impl Folder {
    /// Opens the folder at `real`. `None` when a link or a file is in the way.
    #[cfg(target_os = "linux")]
    pub(crate) fn open(real: &Path) -> io::Result<Option<Self>> {
        Ok(walk(real, Last::Folder)?.map(|open| Self {
            open,
            path: real.to_path_buf(),
        }))
    }

    /// Systems without the plugin sandbox: no plugin is confined there.
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn open(real: &Path) -> io::Result<Option<Self>> {
        let folder = std::fs::symlink_metadata(real)?.is_dir();
        Ok((folder && !has_links(real)).then(|| Self {
            path: real.to_path_buf(),
        }))
    }

    /// Opens the folder at `real`, making what is missing. `None` when a link
    /// or a file is in the way.
    #[cfg(target_os = "linux")]
    pub(crate) fn make(real: &Path) -> io::Result<Option<Self>> {
        Ok(walk(real, Last::Made)?.map(|open| Self {
            open,
            path: real.to_path_buf(),
        }))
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
        let open = Path::new("/proc/self/fd").join(self.open.as_raw_fd().to_string());
        // Only a system without `/proc` lacks it. The user can still save.
        if open.exists() { &open } else { &self.path }.join(name)
    }

    /// A path to `name` in this folder.
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn join(&self, name: &std::ffi::OsStr) -> PathBuf {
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
    let Some(folder) = walk(folder, Last::Folder)? else {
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
