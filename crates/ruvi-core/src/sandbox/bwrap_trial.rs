//! Whether the installed bubblewrap is fit for what Ruvi asks of it, found by
//! trying it: distributions carry fixes back, so its version says little.

use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};

use thiserror::Error;

use super::PROGRAM_SEPARATOR;
use super::bwrap::{
    BWRAP_DISABLE_USERNS, BWRAP_RO_BIND_TRY, BWRAP_UNSHARE_ALL, BWRAP_UNSHARE_USER,
};
use super::child::BWRAP_RO_BIND_FD;

/// bubblewrap: a writable mount, and a new folder.
const BWRAP_BIND: &str = "--bind";
const BWRAP_DIR: &str = "--dir";
/// Where bubblewrap keeps the real root while it makes a sandbox.
const REAL_ROOT_DURING_SETUP: &str = "/oldroot";

/// Why bubblewrap can't make sandboxes for a service.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum BubblewrapProblem {
    /// Links in a writable folder lead it out of the sandbox it is making
    /// (CVE-2026-87766).
    #[error("this bubblewrap has a known flaw (CVE-2026-87766). Update it to 0.12 or newer")]
    FollowsLinks,
    /// It doesn't run, or doesn't know an option.
    #[error("bubblewrap doesn't work here. Ruvi needs 0.12 or newer, not setuid: {0}")]
    Fails(String),
}

/// A bubblewrap that passed the trial.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceBubblewrap(PathBuf);

impl ServiceBubblewrap {
    /// Tries `bwrap`, which must come from Ruvi's own `$PATH`: that it makes
    /// the sandboxes a service asks for, safely.
    ///
    /// # Errors
    /// What is wrong with it.
    pub fn check(bwrap: &Path) -> Result<Self, BubblewrapProblem> {
        if follows_links(bwrap)? {
            return Err(BubblewrapProblem::FollowsLinks);
        }
        let failed = |error: std::io::Error| BubblewrapProblem::Fails(error.to_string());
        let folder = tempfile::tempdir().map_err(failed)?;
        let mut command = trial(bwrap);
        // The folder is open as the standard input, so its number is 0.
        command
            .args([BWRAP_UNSHARE_USER, BWRAP_DISABLE_USERNS])
            .args([BWRAP_RO_BIND_FD, "0"])
            .arg(folder.path())
            .stdin(File::open(folder.path()).map_err(failed)?);
        run(command, bwrap)?;
        Ok(Self(bwrap.to_path_buf()))
    }

    /// Where it is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }
}

/// Whether `bwrap` leaves the sandbox it is making through a link in one of
/// its writable folders, and so creates files elsewhere (CVE-2026-87766).
///
/// # Errors
/// [`BubblewrapProblem::Fails`] when that can't be told.
pub fn follows_links(bwrap: &Path) -> Result<bool, BubblewrapProblem> {
    let failed = |error: std::io::Error| BubblewrapProblem::Fails(error.to_string());
    let trial_dir = tempfile::tempdir().map_err(failed)?;
    let base = trial_dir.path().canonicalize().map_err(failed)?;
    let (writable, outside) = (base.join("writable"), base.join("outside"));
    for dir in [&writable, &outside] {
        std::fs::create_dir(dir).map_err(failed)?;
    }
    let make = |name: &str| {
        let mut command = trial(bwrap);
        command
            .arg(BWRAP_BIND)
            .args([&writable, &writable])
            .arg(BWRAP_DIR)
            .arg(writable.join(name));
        run(command, bwrap)
    };
    make("plain")?;
    if !writable.join("plain").is_dir() {
        return Err(BubblewrapProblem::Fails("it made no folder".to_owned()));
    }
    let real = outside.strip_prefix("/").unwrap_or(&outside);
    let target = Path::new(REAL_ROOT_DURING_SETUP).join(real);
    std::os::unix::fs::symlink(target, writable.join("link")).map_err(failed)?;
    // A fixed one fails here, or stays inside.
    let _ = make("link/made");
    Ok(outside.join("made").exists())
}

/// A sandbox that shows everything read-only.
fn trial(bwrap: &Path) -> Command {
    const ROOT: &str = "/";
    let mut command = Command::new(bwrap);
    command.env_clear().stdin(Stdio::null()).args([
        BWRAP_UNSHARE_ALL,
        BWRAP_RO_BIND_TRY,
        ROOT,
        ROOT,
    ]);
    command
}

/// Held while this process starts a program, by whoever hands it open files:
/// anything else started in that moment would inherit them too.
pub fn one_start_at_a_time() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn run(mut command: Command, bwrap: &Path) -> Result<(), BubblewrapProblem> {
    let program: [&OsStr; 3] = [
        PROGRAM_SEPARATOR.as_ref(),
        bwrap.as_os_str(),
        "--version".as_ref(),
    ];
    command.stdout(Stdio::null()).stderr(Stdio::piped());
    let started = {
        let _turn = one_start_at_a_time();
        command.args(program).spawn()
    };
    match started.and_then(std::process::Child::wait_with_output) {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => {
            let said = String::from_utf8_lossy(&output.stderr);
            Err(BubblewrapProblem::Fails(said.trim().to_owned()))
        }
        Err(error) => Err(BubblewrapProblem::Fails(error.to_string())),
    }
}

#[cfg(test)]
#[path = "../sandbox_bwrap_trial_tests.rs"]
mod tests;
