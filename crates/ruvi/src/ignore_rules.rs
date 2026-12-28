//! Ignore rules that never end. The `ignore` crate opens every file with rules
//! that it finds, and a project can hold a pipe there, or a link to a device.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ruvi_core::sandbox::read_small;

/// Longer than any file with rules.
const MAX_BYTES: u64 = 1024 * 1024;
const GIT_FILE_PREFIX: &str = "gitdir: ";

/// Whether the `ignore` crate would read a file of `dir` that isn't a plain
/// one, or is far too large.
pub(crate) fn has_endless_rules(dir: &Path) -> bool {
    [".ignore", ".gitignore"]
        .iter()
        .any(|name| first_line(&dir.join(name)).is_err())
        || excludes(dir).is_err()
}

/// A file that has no end.
struct Endless;

/// Whether `path` is a folder or `/dev/null`: reading either ends at once, and
/// some people turn rules off with the second.
fn is_nothing(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    let is_null = {
        use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
        let null = Path::new("/dev/null").metadata();
        meta.file_type().is_char_device() && null.is_ok_and(|null| null.rdev() == meta.rdev())
    };
    #[cfg(not(unix))]
    let is_null = false;
    meta.is_dir() || is_null
}

/// The first line of the file at `path`, if it can be read.
fn first_line(path: &Path) -> Result<Option<String>, Endless> {
    match read_small(path, MAX_BYTES) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            Ok(text.lines().next().map(str::to_owned))
        }
        Err(_) if is_nothing(path) => Ok(None),
        Err(err) => match err.kind() {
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
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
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
    };
    first_line(&git_dir.join("info/exclude")).map(drop)
}
