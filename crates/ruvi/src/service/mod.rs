//! A plugin's service: the program its manifest names in `[service]`. It runs
//! in a sandbox of its own, one for each project, and goes on after Ruvi
//! closes, until its work ends (decisions 0066 and 0071).
//!
//! Ruvi starts only what the installed manifest names, never something the
//! plugin sends, and only for a repository the user said yes to
//! ([`Services::allow`]). `crate::services_process` runs it.
//!
//! [`access`] finds what a service is and may do, for a window and again for
//! the process that starts it, [`log`] reads what it said, and [`remove`]
//! ends it before its plugin is removed. [`start`] is the window's side.

mod access;
mod allowed;
mod disk;
mod log;
mod remove;
mod start;

#[cfg(target_os = "linux")]
pub(crate) use access::Found;
pub(crate) use access::Question;
pub(crate) use disk::with_disk;
#[cfg(target_os = "linux")]
pub(crate) use log::explain;
pub(crate) use start::Start;

use std::fs::{File, TryLockError};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ruvi_core::packages::services::services_root;

use crate::config::{XdgPaths, ensure_secure_dir};
use crate::services_process::ServicesProcess;

/// How often Ruvi looks again at a lock it waits for.
const POLL_EVERY: Duration = Duration::from_millis(50);
/// The most it waits for another Ruvi that changes the same file.
const LOCK_LIMIT: Duration = Duration::from_secs(10);

/// The services of this user's plugins. Its calls can wait, so they belong on
/// a worker thread.
#[derive(Clone, Debug)]
pub struct Services {
    paths: XdgPaths,
    process: ServicesProcess,
}

impl Services {
    /// The services of the plugins in `paths`.
    #[must_use]
    pub fn new(paths: XdgPaths) -> Self {
        Self {
            process: ServicesProcess::new(paths.clone()),
            paths,
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn with_process(paths: XdgPaths, process: ServicesProcess) -> Self {
        Self { paths, process }
    }

    /// The process that runs them.
    pub(crate) const fn process(&self) -> &ServicesProcess {
        &self.process
    }

    /// The repository of each plugin whose service the user allowed.
    fn allowed_file(&self) -> PathBuf {
        services_root(&self.paths.plugins_dir()).join("allowed.toml")
    }

    /// Takes the turn of `name` until [`Turn`] is dropped. The file stays:
    /// removing it would let two Ruvis lock different files.
    fn turn(&self, name: &str) -> Result<Turn, String> {
        let root = services_root(&self.paths.plugins_dir());
        let path = root.join(format!("{name}.lock"));
        let fail = |err: std::io::Error| format!("cannot lock {}: {err}", path.display());
        ensure_secure_dir(&root).map_err(fail)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(fail)?;
        let end = Instant::now() + LOCK_LIMIT;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Turn(file)),
                Err(TryLockError::Error(err)) => return Err(fail(err)),
                Err(TryLockError::WouldBlock) if Instant::now() >= end => {
                    return Err(format!("another Ruvi keeps {} locked", path.display()));
                }
                Err(TryLockError::WouldBlock) => std::thread::sleep(POLL_EVERY),
            }
        }
    }
}

/// A lock that is held. Unlocked by hand: a process that another thread is
/// just starting can hold a copy of the file for a moment.
#[derive(Debug)]
struct Turn(File);

impl Drop for Turn {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) mod tests;
