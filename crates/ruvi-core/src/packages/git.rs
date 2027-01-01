//! `git` as the package layer runs it: on its own directory, never on the
//! repository Ruvi was opened in.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::PackageError;
use super::download::{BYTES_PER_MIB, STALL_BYTES_PER_SEC, STALL_SECS};
use super::limits::{self, Limits, PACKAGE_LIMITS};
use crate::git_internals::REPOSITORY_ENV;
use crate::sandbox::system_command;

/// Maximum number of attempts for a `git fetch` call.
const FETCH_ATTEMPTS: usize = 3;
/// Base delay between `git fetch` retry attempts (doubles on each retry).
const FETCH_BACKOFF: Duration = Duration::from_millis(250);

/// What `git` says when there is no repository at an address. Asking again
/// gives the same answer.
const NO_REPOSITORY: &str = "does not appear to be a git repository";

/// Settings that win over every config file: no hooks and no `ext::`
/// transport, which runs commands.
const SAFE_CONFIG: [&str; 8] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "advice.detachedHead=false",
    // One pack file, never loose objects, so the file limit covers a fetch.
    "-c",
    "fetch.unpackLimit=1",
];

/// `sh` script that runs its arguments with a limit on the size of each file,
/// given in the 512-byte blocks of POSIX as `$0`. `git fetch` has no such
/// option, and stopping `git` does not stop the helpers that download for it:
/// they inherit this limit. Raising a lower limit of the user's fails, which
/// keeps the lower one.
#[cfg(unix)]
const WITH_FILE_LIMIT: &str = "ulimit -f \"$0\" 2>/dev/null; exec \"$@\"";
#[cfg(unix)]
const POSIX_BLOCK_BYTES: u64 = 512;

/// Runs `git <args>` in `dir` and returns its trimmed output. Only the user's
/// own configuration and that of a repository in `dir` itself apply. Never
/// prompts for credentials. `url` is only for the error message.
pub(super) fn git(dir: &Path, url: &str, args: &[&str]) -> Result<String, PackageError> {
    git_within(dir, url, args, &PACKAGE_LIMITS)
}

/// [`git`] under other `limits`.
pub(super) fn git_within(
    dir: &Path,
    url: &str,
    args: &[&str],
    limits: &Limits,
) -> Result<String, PackageError> {
    let git_err = |message: String| PackageError::Git {
        url: url.to_owned(),
        message,
    };
    let mut command = git_command(limits);
    command
        .current_dir(dir)
        .args(SAFE_CONFIG)
        .args(["-c", &format!("http.lowSpeedLimit={STALL_BYTES_PER_SEC}")])
        .args(["-c", &format!("http.lowSpeedTime={STALL_SECS}")])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");
    for name in REPOSITORY_ENV {
        command.env_remove(name);
    }
    if let Some(parent) = dir.parent() {
        // Do not look for a repository above `dir`.
        command.env("GIT_CEILING_DIRECTORIES", parent);
    }
    let output = limits::run(&mut command, "git", dir, limits).map_err(git_err)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else if limits::measure(dir, limits).is_ok_and(|largest| largest >= limits.file_bytes) {
        // `git` itself only says that a helper died.
        Err(git_err(format!(
            "the download is larger than {} MiB",
            limits.file_bytes / BYTES_PER_MIB
        )))
    } else {
        Err(git_err(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ))
    }
}

/// Fetches a single pinned commit with bounded retries on transient failures.
pub(super) fn fetch_within(
    dir: &Path,
    url: &str,
    rev: &str,
    limits: &Limits,
) -> Result<String, PackageError> {
    let args = ["fetch", "--quiet", "--depth", "1", "--", url, rev];
    retry_with_backoff(FETCH_ATTEMPTS, FETCH_BACKOFF, || {
        git_within(dir, url, &args, limits)
    })
}

fn is_non_transient(err: &PackageError) -> bool {
    match err {
        PackageError::RevMismatch { .. } => true,
        PackageError::Git { message, .. } => {
            message.contains("the download is larger than")
                || message.contains("the package takes more than")
                || message.contains("the package has more than")
                || message.contains("it printed too much")
                || message.contains("is not installed")
                || message.contains("is not a full commit hash")
                || message.contains(NO_REPOSITORY)
        }
        _ => false,
    }
}

fn retry_with_backoff<T>(
    attempts: usize,
    base_delay: Duration,
    mut op: impl FnMut() -> Result<T, PackageError>,
) -> Result<T, PackageError> {
    let mut delay = base_delay;
    let mut attempt = 0;
    loop {
        attempt += 1;
        match op() {
            Ok(value) => return Ok(value),
            Err(err) if attempt >= attempts || is_non_transient(&err) => return Err(err),
            Err(_) => {
                if !delay.is_zero() {
                    std::thread::sleep(delay);
                    delay = delay.saturating_mul(2);
                }
            }
        }
    }
}

#[cfg(unix)]
fn git_command(limits: &Limits) -> Command {
    let blocks = limits.file_bytes / POSIX_BLOCK_BYTES;
    let mut command = system_command("sh");
    command.args(["-c", WITH_FILE_LIMIT, &blocks.to_string(), "git"]);
    command
}

#[cfg(not(unix))]
fn git_command(_limits: &Limits) -> Command {
    system_command("git")
}

#[cfg(all(test, unix))]
#[path = "git_tests.rs"]
mod tests;
