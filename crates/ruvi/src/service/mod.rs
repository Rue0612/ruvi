//! A plugin's service: the program its manifest names in `[service]`. It runs
//! in a sandbox of its own, one for each project, and goes on after Ruvi
//! closes, until its work ends (decisions 0066 and 0071).
//!
//! Ruvi starts only what the installed manifest names, never something the
//! plugin sends, and only with the plugin's `service` section in
//! `config.toml`. `crate::services_process` runs it.
//!
//! [`access`] finds what a service is and may do, for a window and again for
//! the process that starts it, [`log`] reads what it said, and [`remove`]
//! ends it before its plugin is removed. [`start`] is the window's side.

mod access;
mod disk;
#[cfg(target_os = "linux")]
mod log;
mod remove;
mod start;

#[cfg(target_os = "linux")]
pub(crate) use access::Found;
pub(crate) use disk::with_disk;
#[cfg(target_os = "linux")]
pub(crate) use log::explain;

use crate::config::XdgPaths;
use crate::services_process::ServicesProcess;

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
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) mod tests;
