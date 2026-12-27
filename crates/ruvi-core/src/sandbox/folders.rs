//! Making folders where a plugin can write, without following its links.

use std::ffi::OsStr;
#[cfg(target_os = "linux")]
use std::fs::File;
use std::path::Path;

use super::places::Refused;
#[cfg(target_os = "linux")]
use super::places::open_without_links;
#[cfg(target_os = "linux")]
use super::way::follow;

/// Makes `folders`, each in the one before it and the first in `base`, for
/// the user alone. One can be there already, but a link never is followed.
#[cfg(target_os = "linux")]
pub(super) fn make_folders(base: &Path, folders: &[&OsStr]) -> Result<(), Refused> {
    use rustix::fs::{Mode, OFlags, mkdirat, openat};
    use rustix::io::Errno;

    let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::DIRECTORY;
    let base = follow(base).real;
    let failed = |path: &Path, source: std::io::Error| Refused::Open {
        path: path.to_path_buf(),
        source,
    };
    let Some((Some(mut at), _)) = open_without_links(&base).map_err(|e| failed(&base, e))? else {
        return Err(Refused::Link(base));
    };
    let mut path = base;
    for name in folders {
        path.push(name);
        match mkdirat(&at, *name, Mode::RWXU) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(err) => return Err(failed(&path, err.into())),
        }
        at = match openat(&at, *name, flags, Mode::empty()) {
            Ok(next) => File::from(next),
            Err(Errno::NOTDIR | Errno::LOOP) => return Err(Refused::Link(path)),
            Err(err) => return Err(failed(&path, err.into())),
        };
    }
    Ok(())
}

/// Systems without the plugin sandbox have no services.
#[cfg(not(target_os = "linux"))]
pub(super) fn make_folders(base: &Path, _folders: &[&OsStr]) -> Result<(), Refused> {
    Err(Refused::Open {
        path: base.to_path_buf(),
        source: std::io::ErrorKind::Unsupported.into(),
    })
}
