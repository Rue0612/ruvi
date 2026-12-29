//! The lock that lets one Ruvi at a time change packages.

use std::fs::File;
use std::path::Path;

use super::PackageError;
use crate::persistence::create_private_dir;

/// An exclusive lock on a file, held until dropped.
#[derive(Debug)]
pub struct PackageGuard(File);

impl PackageGuard {
    /// Takes the lock on `path`. With `wait = false` it fails with
    /// [`PackageError::Busy`] when another Ruvi holds it.
    ///
    /// # Errors
    /// [`PackageError::Busy`], or [`PackageError::Lock`] when the file cannot
    /// be created.
    pub fn take(path: &Path, wait: bool) -> Result<Self, PackageError> {
        let lock_err = |e: std::io::Error| PackageError::Lock(format!("{}: {e}", path.display()));
        if let Some(parent) = path.parent() {
            create_private_dir(parent).map_err(lock_err)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .map_err(lock_err)?;
        if wait {
            file.lock().map_err(lock_err)?;
        } else {
            file.try_lock().map_err(|e| match e {
                std::fs::TryLockError::WouldBlock => PackageError::Busy,
                std::fs::TryLockError::Error(e) => lock_err(e),
            })?;
        }
        Ok(Self(file))
    }
}

impl Drop for PackageGuard {
    /// Unlocks explicitly instead of relying on closing the file. `flock`
    /// locks belong to the open file description, so a child process forked
    /// by another thread (for example a `git` spawned by a parallel install)
    /// can hold a copy of the descriptor for a moment and keep the lock alive
    /// after this guard is gone, making the next one fail with `Busy`.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_it_releases_the_lock_even_if_the_descriptor_was_copied() {
        // A child forked by another thread briefly holds a copy of every open
        // descriptor. Closing ours must not be what releases the lock.
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("new").join("guard");
        let guard = PackageGuard::take(&path, false).unwrap();
        assert_eq!(
            PackageGuard::take(&path, false).unwrap_err(),
            PackageError::Busy
        );
        let copy = guard.0.try_clone().unwrap();
        drop(guard);
        assert!(PackageGuard::take(&path, false).is_ok());
        drop(copy);
    }
}
