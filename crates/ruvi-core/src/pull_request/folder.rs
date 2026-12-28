//! The folder of a sending. It holds accepted code, so none is left behind.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use tempfile::TempDir;

const PREFIX: &str = "ruvi-pull-request-";
/// Older ones are of a Ruvi that ended without its last steps.
const LEFT_BEHIND: Duration = Duration::from_secs(24 * 60 * 60);

/// The folders in use now.
static OPEN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn open() -> MutexGuard<'static, Vec<PathBuf>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Deletes the folders of every sending. For when Ruvi closes, after its
/// programs ended.
pub fn discard_all() {
    for folder in std::mem::take(&mut *open()) {
        // Nobody asks any more.
        let _ = fs::remove_dir_all(folder);
    }
}

/// A folder that only the user reads, deleted with this.
#[derive(Debug)]
pub(super) struct Folder(TempDir);

impl Folder {
    pub(super) fn new() -> io::Result<Self> {
        let above = std::env::temp_dir().canonicalize()?;
        delete_old(&above, SystemTime::now());
        let dir = tempfile::Builder::new().prefix(PREFIX).tempdir_in(above)?;
        open().push(dir.path().to_path_buf());
        Ok(Self(dir))
    }

    pub(super) fn path(&self) -> &Path {
        self.0.path()
    }

    /// The folder that holds it.
    pub(super) fn above(&self) -> &Path {
        self.path().parent().unwrap_or_else(|| self.path())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        open().retain(|folder| folder != self.0.path());
    }
}

/// Deletes the folders in `above` that were left behind long before `now`.
fn delete_old(above: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(above) else {
        return;
    };
    for entry in entries.flatten() {
        let named = entry.file_name().to_string_lossy().starts_with(PREFIX);
        // Not through a link, which anybody may put there.
        let old = |held: fs::Metadata| {
            let age = held
                .modified()
                .ok()
                .and_then(|at| now.duration_since(at).ok());
            held.is_dir() && age.is_some_and(|age| age > LEFT_BEHIND)
        };
        if named && entry.metadata().is_ok_and(old) {
            // It fails for another user's.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_old_folders_of_sendings_are_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let made = dir.path().join(format!("{PREFIX}a"));
        let other = dir.path().join("other");
        for folder in [&made, &other] {
            fs::create_dir(folder).unwrap();
        }
        let now = SystemTime::now();
        delete_old(dir.path(), now);
        assert!(made.exists());
        delete_old(dir.path(), now + LEFT_BEHIND * 2);
        assert!(!made.exists() && other.exists());
    }
}
