//! The copy of this program that starts every sandbox.
//!
//! An update, or a build of Ruvi itself, replaces the file that Ruvi was
//! started from. A service must go on making sandboxes with the program that
//! made its own, and bubblewrap can't mount a file that is gone.

use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;

use ruvi_core::packages::services::services_root;

use crate::config::{XdgPaths, ensure_secure_dir};

/// This very program, also after its file was replaced.
pub(super) const THIS_PROGRAM: &str = "/proc/self/exe";
/// Its copy, beside the services: no plugin and no service can change that
/// folder, and no plugin has a dot in its name.
const COPY_NAME: &str = "ruvi.running";
const NEW_NAME: &str = "ruvi.running.new";
const COPY_MODE: u32 = 0o500;

/// The copy, which goes away with this value.
#[derive(Debug)]
pub(super) struct OwnCopy(PathBuf);

impl OwnCopy {
    /// Makes the copy, in place of one that a crash left. Only the holder of
    /// the process's lock may.
    pub(super) fn make(paths: &XdgPaths) -> io::Result<Self> {
        let dir = services_root(&paths.plugins_dir());
        ensure_secure_dir(&dir)?;
        let new = Self(dir.join(NEW_NAME));
        match std::fs::remove_file(&new.0) {
            Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .mode(COPY_MODE)
            .open(&new.0)?;
        io::copy(&mut File::open(THIS_PROGRAM)?, &mut file)?;
        // Closed first: a file open for writing can't be run.
        drop(file);
        let copy = Self(dir.join(COPY_NAME));
        std::fs::rename(&new.0, &copy.0)?;
        Ok(copy)
    }

    pub(super) fn path(&self) -> PathBuf {
        self.0.clone()
    }
}

impl Drop for OwnCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
