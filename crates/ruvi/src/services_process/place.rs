//! Where the process of a user is found: its lock, its socket and its log.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use rustix::process::geteuid;
use ruvi_core::persistence::create_private_dir;

use crate::config::XdgPaths;

/// Where the system keeps the sockets of the user.
pub(super) const RUNTIME_DIR_VAR: &str = "XDG_RUNTIME_DIR";
/// The same place, for a Ruvi that was started without the variable.
const RUNTIME_DIRS: &str = "/run/user";
/// Ruvi's directory in it.
const RUVI_DIR: &str = "ruvi";
const LOCK_FILE: &str = "services.lock";
const LOG_FILE: &str = "services.log";
/// Only the user may open the lock, and only to write: a plugin that can read
/// the directory could take the lock otherwise.
const LOCK_MODE: u32 = 0o200;
/// Permission of the group and of others to write.
const WRITABLE_BY_OTHERS: u32 = 0o022;

/// The lock that only one process holds, until this is dropped.
#[derive(Debug)]
pub(crate) struct ServicesLock(File);

impl Drop for ServicesLock {
    /// Closing the file isn't enough. A program that another thread is
    /// starting holds a copy of it until it has started, and the lock would
    /// stay taken until then.
    fn drop(&mut self) {
        // A failure leaves only the close, and there is nobody to tell.
        let _ = self.0.unlock();
    }
}

/// The files of the process.
#[derive(Clone, Debug)]
pub(super) struct Place {
    pub(super) socket: PathBuf,
    /// Says what a window must send to be heard.
    pub(super) key: PathBuf,
    pub(super) log: PathBuf,
    /// The folder of the services' sockets, which are for no other data
    /// directory.
    pub(super) services: PathBuf,
    lock: PathBuf,
}

/// `$XDG_RUNTIME_DIR`.
pub(super) fn runtime_dir() -> Option<OsString> {
    std::env::var_os(RUNTIME_DIR_VAR)
}

/// The directories where the socket can be, the best first. The last one is
/// there on every system.
pub(super) fn socket_dirs(paths: &XdgPaths, runtime: Option<OsString>) -> Vec<PathBuf> {
    let by_user = Path::new(RUNTIME_DIRS).join(geteuid().as_raw().to_string());
    let mut dirs: Vec<PathBuf> = runtime
        .map(PathBuf::from)
        .into_iter()
        .chain([by_user])
        .filter(|dir| dir.is_absolute() && check_private(dir).is_ok())
        .map(|dir| dir.join(RUVI_DIR))
        .collect();
    dirs.push(paths.state_dir.clone());
    dirs
}

/// Whether `dir` is `root` or in it.
pub(super) fn holds(root: &Path, dir: &Path) -> bool {
    let real = |path: &Path| {
        // A directory that isn't there yet will be made where its parent is.
        path.canonicalize().unwrap_or_else(|_| {
            let parent = path.parent().and_then(|dir| dir.canonicalize().ok());
            match (parent, path.file_name()) {
                (Some(parent), Some(name)) => parent.join(name),
                _ => path.to_path_buf(),
            }
        })
    };
    dir.starts_with(root) || real(dir).starts_with(real(root))
}

impl Place {
    /// The place for the data directory of `paths`, whose directories it makes.
    ///
    /// # Errors
    /// When somebody else could change what is there.
    pub(super) fn find(paths: &XdgPaths, runtime: Option<OsString>) -> Result<Self, String> {
        let fail = |dir: &Path, err: &dyn std::fmt::Display| format!("{}: {err}", dir.display());
        let mut dirs = socket_dirs(paths, runtime);
        let dir = dirs.swap_remove(0);
        for dir in [&paths.data_dir, &paths.state_dir, &dir] {
            create_private_dir(dir).map_err(|err| fail(dir, &err))?;
            check_private(dir).map_err(|err| fail(dir, &err))?;
        }
        // Each data directory has its own plugins, so its own process.
        let data = std::fs::metadata(&paths.data_dir).map_err(|err| fail(&paths.data_dir, &err))?;
        let name = format!("services-{}-{}", data.dev(), data.ino());
        Ok(Self {
            socket: dir.join(format!("{name}.sock")),
            key: dir.join(format!("{name}.key")),
            log: paths.state_dir.join(LOG_FILE),
            // Short, because the path of a socket can't be long.
            services: dir.join(format!("{:x}-{:x}", data.dev(), data.ino())),
            lock: paths.data_dir.join(LOCK_FILE),
        })
    }

    /// Takes the lock that only one process holds, for as long as it lives.
    /// `None` when another one has it.
    pub(super) fn lock(&self) -> Result<Option<ServicesLock>, String> {
        let fail = |err: std::io::Error| format!("cannot lock {}: {err}", self.lock.display());
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(LOCK_MODE)
            .open(&self.lock)
            .map_err(fail)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(ServicesLock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(err)) => Err(fail(err)),
        }
    }
}

/// Checks that `dir` is a directory of this user that nobody else can change.
fn check_private(dir: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(dir).map_err(|err| err.to_string())?;
    if !meta.is_dir() {
        Err("not a directory".to_owned())
    } else if meta.uid() != geteuid().as_raw() {
        Err("it belongs to another user".to_owned())
    } else if meta.mode() & WRITABLE_BY_OTHERS != 0 {
        Err(format!(
            "others can write in it. If nobody else should, run: chmod go-w '{}'",
            dir.display()
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
