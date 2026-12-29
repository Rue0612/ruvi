//! Ignore rules that never end. The `ignore` crate opens every file with rules
//! that it finds, and a project can hold a pipe there, or a link to a device.

use std::fs::Metadata;
use std::io::{self, ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use ruvi_core::sandbox::{LastLink, open_plain, read_small};

/// Longer than any file with rules.
const MAX_BYTES: u64 = 1024 * 1024;
const GIT_FILE_PREFIX: &str = "gitdir: ";

/// Whether the `ignore` crate would read a file of `dir` that isn't a plain
/// one, or is far too large.
pub(crate) fn has_endless_rules(dir: &Path) -> bool {
    [".ignore", ".gitignore"]
        .iter()
        .any(|name| check_rules(&dir.join(name)).is_err())
        || excludes(dir).is_err()
}

/// A file that has no end.
struct Endless;

/// Cached device ID of `/dev/null` so we stat it at most once per process.
#[cfg(unix)]
fn null_rdev() -> Option<u64> {
    use std::os::unix::fs::MetadataExt as _;
    use std::sync::OnceLock;

    static NULL_RDEV: OnceLock<Option<u64>> = OnceLock::new();
    *NULL_RDEV.get_or_init(|| Path::new("/dev/null").metadata().ok().map(|m| m.rdev()))
}

/// Whether `meta` refers to `/dev/null`.
fn is_null_device(meta: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
        meta.file_type().is_char_device() && null_rdev().is_some_and(|rdev| rdev == meta.rdev())
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// Whether `path` is a folder or `/dev/null`: reading either ends at once, and
/// some people turn rules off with the second.
fn is_nothing(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    meta.is_dir() || is_null_device(&meta)
}

/// Checks a rules file using metadata first, avoiding opening normal files
/// while still probing zero-byte files that may stream endlessly (such as
/// virtual files).
fn check_rules(path: &Path) -> Result<(), Endless> {
    let Ok(meta) = std::fs::metadata(path) else {
        return Ok(());
    };
    if meta.is_dir() {
        return Ok(());
    }
    if meta.is_file() {
        if meta.len() > MAX_BYTES {
            return Err(Endless);
        }
        if meta.len() > 0 {
            return Ok(());
        }
        return probe_empty_file(path);
    }
    if is_null_device(&meta) {
        Ok(())
    } else {
        Err(Endless)
    }
}

/// Reads a zero-byte regular file with a non-blocking cap so virtual files
/// that report length 0 but stream endlessly are still caught.
fn probe_empty_file(path: &Path) -> Result<(), Endless> {
    let file = match open_plain(path, LastLink::Follow) {
        Ok(file) => file,
        Err(err) => {
            return match err.kind() {
                ErrorKind::InvalidInput if is_nothing(path) => Ok(()),
                ErrorKind::InvalidInput | ErrorKind::WouldBlock => Err(Endless),
                _ => Ok(()),
            };
        }
    };
    match io::copy(&mut file.take(MAX_BYTES + 1), &mut io::sink()) {
        Ok(len) if len > MAX_BYTES => Err(Endless),
        Ok(_) => Ok(()),
        Err(err) if err.kind() == ErrorKind::WouldBlock => Err(Endless),
        Err(_) => Ok(()),
    }
}

/// The first line of the file at `path`, if it can be read.
fn first_line(path: &Path) -> Result<Option<String>, Endless> {
    match read_small(path, MAX_BYTES) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            Ok(text.lines().next().map(str::to_owned))
        }
        Err(err) => match err.kind() {
            ErrorKind::InvalidInput if is_nothing(path) => Ok(None),
            ErrorKind::InvalidInput | ErrorKind::FileTooLarge | ErrorKind::WouldBlock => {
                Err(Endless)
            }
            _ => Ok(None),
        },
    }
}

/// Looks at `info/exclude` of the repository in `dir`, and at the files that
/// lead there, as the crate follows them.
fn excludes(dir: &Path) -> Result<(), Endless> {
    let dot_git = dir.join(".git");
    let Ok(meta) = std::fs::metadata(&dot_git) else {
        return Ok(());
    };
    let git_dir = if meta.is_dir() {
        dot_git
    } else if meta.is_file() {
        if meta.len() > MAX_BYTES {
            return Err(Endless);
        }
        let line = first_line(&dot_git)?;
        let Some(target) = line
            .as_deref()
            .and_then(|line| line.strip_prefix(GIT_FILE_PREFIX))
        else {
            return Ok(());
        };
        let target = PathBuf::from(target);
        let Some(common) = first_line(&target.join("commondir"))? else {
            return Ok(());
        };
        if common.starts_with('.') {
            target.join(common)
        } else {
            common.into()
        }
    } else if is_null_device(&meta) {
        return Ok(());
    } else {
        return Err(Endless);
    };
    check_rules(&git_dir.join("info/exclude"))
}
