//! Running `git` in a repository nobody trusts.
//!
//! Nothing its configuration names may run: no filters or text conversion,
//! no file system monitor, no hooks and no transport that would fetch a
//! missing object of a partial clone. Callers only use commands that apply
//! no filter.

use std::path::Path;
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

use crate::git_internals::REPOSITORY_ENV;
use crate::sandbox::system_command;
use crate::timed::{run_until, run_writer_until};

/// The largest output read, and so the largest indexed file with signs.
const MAX_OUTPUT_BYTES: u64 = 10 * 1024 * 1024;
/// How long each call may take. Only the thread of the signs waits for it.
pub(super) const LIMIT: Duration = Duration::from_secs(10);
/// Settings that win over every config file.
const SAFE_CONFIG: [&str; 4] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
];
/// Environment of every call: no fetching (an empty list of protocols wins
/// over the configuration, also in a `git` without `GIT_NO_LAZY_FETCH`), no
/// replaced objects, no writes to the index only to refresh it and no prompts.
const SAFE_ENV: [(&str, &str); 5] = [
    ("GIT_ALLOW_PROTOCOL", ""),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
];
/// Told when `git` failed without saying why.
const NO_REASON: &str = "git failed";

/// A `git` in `dir` with these settings. The config of the repository can make
/// it wait for ever, so it needs a limit ([`run_until`]).
pub fn safe_git(dir: &Path) -> Command {
    let mut command = system_command("git");
    command.arg("-C").arg(dir).args(SAFE_CONFIG).envs(SAFE_ENV);
    for name in REPOSITORY_ENV {
        command.env_remove(name);
    }
    command
}

/// What `git` printed when it did what it was asked, and not too much.
fn whole((status, output): (ExitStatus, Vec<u8>)) -> Option<Vec<u8>> {
    (status.success() && output.len() as u64 <= MAX_OUTPUT_BYTES).then_some(output)
}

/// Runs `git <args>` in `dir` and returns what it printed, or `None` when it
/// failed, took too long or printed more than [`MAX_OUTPUT_BYTES`].
pub(super) fn read(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    read_within(dir, args, LIMIT)
}

/// [`read`] under another `limit`.
pub(super) fn read_within(dir: &Path, args: &[&str], limit: Duration) -> Option<Vec<u8>> {
    let mut command = safe_git(dir);
    command.arg("--literal-pathspecs").args(args);
    let end = Instant::now() + limit;
    whole(run_until(command, MAX_OUTPUT_BYTES + 1, end).ok()?)
}

/// Runs `git <args>` in `dir` with `input`, for a command that writes.
/// Returns what it printed, warnings too, or the first line of its error.
pub(super) fn write(dir: &Path, args: &[&str], input: Vec<u8>) -> Result<Vec<u8>, String> {
    let mut command = safe_git(dir);
    // Its errors are shown, and tests read them.
    command.env("LC_ALL", "C").args(args);
    let end = Instant::now() + LIMIT;
    let (status, output) = run_writer_until(command, input, MAX_OUTPUT_BYTES, end)
        .map_err(|error| error.to_string())?;
    if status.success() {
        return Ok(output);
    }
    let said = String::from_utf8_lossy(&output);
    let line = said.lines().next().unwrap_or(NO_REASON);
    let line = line.trim_start_matches("fatal: ");
    Err(line.trim_start_matches("error: ").to_owned())
}
