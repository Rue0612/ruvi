//! Running `git` in a repository nobody trusts.
//!
//! Nothing its configuration names may run: no filters or text conversion,
//! no file system monitor, no hooks and no transport that would fetch a
//! missing object of a partial clone. Callers only use commands that apply
//! no filter.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use crate::git_internals::REPOSITORY_ENV;

/// The largest output read, and so the largest indexed file with signs.
const MAX_OUTPUT_BYTES: u64 = 10 * 1024 * 1024;
/// Settings that win over every config file.
const SAFE_CONFIG: [&str; 4] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
];
/// Environment of every call: no fetching (an empty list of protocols wins
/// over the configuration, also in a `git` without `GIT_NO_LAZY_FETCH`), no
/// replaced objects, no writes to the index only to refresh it, no prompts
/// and messages in English.
const SAFE_ENV: [(&str, &str); 6] = [
    ("GIT_ALLOW_PROTOCOL", ""),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("LC_ALL", "C"),
];
/// Told when `git` failed without saying why.
const NO_REASON: &str = "git failed";

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .arg("--literal-pathspecs")
        .args(SAFE_CONFIG)
        .args(args)
        .envs(SAFE_ENV)
        .stdout(Stdio::piped());
    for name in REPOSITORY_ENV {
        command.env_remove(name);
    }
    command
}

/// What `child` prints, or `None` when that is more than
/// [`MAX_OUTPUT_BYTES`].
fn output(child: &mut Child) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    let read = child
        .stdout
        .take()?
        .take(MAX_OUTPUT_BYTES + 1)
        .read_to_end(&mut output);
    if read.is_err() || output.len() as u64 > MAX_OUTPUT_BYTES {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    Some(output)
}

/// Runs `git <args>` in `dir` and returns what it printed, or `None` when it
/// failed or printed too much.
pub(super) fn read(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut child = command(dir, args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let output = output(&mut child)?;
    child.wait().ok()?.success().then_some(output)
}

/// Runs `git <args>` in `dir` with `input`, for a command that writes.
/// Returns what it printed, or the first line of its error.
///
/// `git` must read all of `input` before it prints much.
pub(super) fn write(dir: &Path, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let failed = |error: std::io::Error| error.to_string();
    let mut child = command(dir, args)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        // `git` that stops early says why itself.
        let _ = stdin.write_all(input);
    }
    let out = child.wait_with_output().map_err(failed)?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let line = said.lines().next().unwrap_or(NO_REASON);
    let line = line.trim_start_matches("fatal: ");
    Err(line.trim_start_matches("error: ").to_owned())
}
