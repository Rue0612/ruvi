//! `git` as the package layer runs it: on its own directory, never on the
//! repository Ruvi was opened in.

use std::path::Path;
use std::process::Command;

use super::PackageError;
use super::download::{BYTES_PER_MIB, STALL_BYTES_PER_SEC, STALL_SECS};
use super::limits::{self, Limits, PACKAGE_LIMITS};

/// Variables that point `git` at a repository. `git commit` sets some of them
/// for its editor, which may be Ruvi.
const REPOSITORY_ENV: [&str; 8] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_DIR",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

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

#[cfg(unix)]
fn git_command(limits: &Limits) -> Command {
    let blocks = limits.file_bytes / POSIX_BLOCK_BYTES;
    let mut command = Command::new("sh");
    command.args(["-c", WITH_FILE_LIMIT, &blocks.to_string(), "git"]);
    command
}

#[cfg(not(unix))]
fn git_command(_limits: &Limits) -> Command {
    Command::new("git")
}

#[cfg(all(test, unix))]
#[path = "git_tests.rs"]
mod tests;
