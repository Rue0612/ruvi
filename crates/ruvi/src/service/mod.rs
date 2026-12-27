//! A plugin's service: the program its manifest names in `[service]`, which
//! runs outside the plugin sandbox and goes on after Ruvi closes, until its
//! work ends (decision 0066).
//!
//! Ruvi starts only what the installed manifest names, never something the
//! plugin sends, and only for a repository the user said yes to
//! ([`Services::allow`]). One lock for each plugin makes the windows of the
//! user take turns, so that they start one service.
//!
//! [`socket`] sees whether a service runs, [`launch`] runs its programs,
//! [`exec`] is what `ruvi --service-exec` does, and [`remove`] ends a service
//! before its plugin is removed.

mod allowed;
pub mod exec;
mod launch;
mod remove;
mod socket;
mod start;

pub(crate) use launch::last_line;
pub(crate) use start::reap;

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ruvi_core::packages::services::{service_dir, services_root};
use ruvi_protocols::plugin::ServiceStartResult;

use crate::config::{XdgPaths, ensure_secure_dir};

/// File in the plugin's service directory with the version Ruvi started last.
const STARTED_FILE: &str = "started";
/// How often Ruvi looks again at something it waits for.
const POLL_EVERY: Duration = Duration::from_millis(50);

/// The most Ruvi waits for a service.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// Until a started service answers.
    answer: Duration,
    /// Until `stop` ends.
    stop: Duration,
    /// Until another Ruvi is done with the service: more than it may take.
    lock: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            answer: Duration::from_secs(10),
            stop: Duration::from_secs(30),
            lock: Duration::from_secs(45),
        }
    }
}

/// What the user is asked before a service starts for the first time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// File name of the program.
    pub program: String,
    /// Repository it was installed from.
    pub url: String,
}

/// What came of [`Services::start`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// The service runs.
    Ready(ServiceStartResult),
    /// Nothing started: the user has to say yes first.
    Ask(Question),
}

/// Starts and stops the services of this user's plugins. Its calls wait, so
/// they belong on a worker thread.
#[derive(Clone, Debug)]
pub struct Services {
    paths: XdgPaths,
    /// What runs a service's program, before the program and its arguments.
    launcher: Vec<OsString>,
    limits: Limits,
}

impl Services {
    /// Services run through this very binary (`ruvi --service-exec`).
    #[must_use]
    pub fn new(paths: XdgPaths) -> Self {
        let launcher = std::env::current_exe()
            .map(|ruvi| vec![ruvi.into_os_string(), exec::SERVICE_EXEC_FLAG.into()]);
        Self::with_launcher(paths, launcher.unwrap_or_default())
    }

    fn with_launcher(paths: XdgPaths, launcher: Vec<OsString>) -> Self {
        Self {
            paths,
            launcher,
            limits: Limits::default(),
        }
    }

    /// The repository of each plugin whose service the user allowed.
    fn allowed_file(&self) -> PathBuf {
        services_root(&self.paths.plugins_dir()).join("allowed.toml")
    }

    fn started_file(&self, plugin: &str) -> PathBuf {
        service_dir(&self.paths.plugins_dir(), plugin).join(STARTED_FILE)
    }

    /// Where the errors of `plugin`'s service go.
    fn log_file(&self, plugin: &str) -> PathBuf {
        self.paths.state_dir.join(format!("{plugin}-service.log"))
    }

    /// Takes the turn of `name` (a plugin, or the list of yeses) until
    /// [`Turn`] is dropped. The file stays: removing it would let two Ruvis
    /// lock different files.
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
        let end = Instant::now() + self.limits.lock;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Turn(file)),
                Err(TryLockError::Error(err)) => return Err(fail(err)),
                Err(TryLockError::WouldBlock) if Instant::now() >= end => {
                    return Err("another Ruvi is still starting or stopping it".to_owned());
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

#[cfg(all(test, unix))]
pub(crate) mod tests;
