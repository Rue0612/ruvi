//! What the Git index holds for a file.
//!
//! The file may be in a repository nobody trusts, so `git` only reads here:
//! the index and one object. Nothing its configuration names may run: no
//! filters or text conversion (`cat-file blob` applies neither), no file
//! system monitor, no hooks and no transport that would fetch a missing
//! object of a partial clone.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::git_internals::{REPOSITORY_ENV, is_git_internal};

/// The largest indexed file signs are computed for.
const MAX_INDEXED_BYTES: u64 = 10 * 1024 * 1024;
/// Settings that win over every config file.
const SAFE_CONFIG: [&str; 4] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
];
/// Environment of every call: no fetching (an empty list of protocols wins
/// over the configuration, also in a `git` without `GIT_NO_LAZY_FETCH`), no
/// replaced objects, no writes to the index and no prompts.
const SAFE_ENV: [(&str, &str); 5] = [
    ("GIT_ALLOW_PROTOCOL", ""),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
];
/// Modes of regular files in the index; links and submodules get no signs.
const FILE_MODES: [&str; 2] = ["100644", "100755"];

/// What a buffer is compared with.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Base {
    /// The indexed text of the file.
    Indexed(String),
    /// A file of a repository that Git doesn't track and doesn't ignore.
    Untracked,
    /// Nothing: no repository, an ignored or unmerged file, or no `git`.
    Nothing,
}

/// A `git` in `dir` that only reads and shows nothing.
pub fn safe_git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(dir)
        .args(SAFE_CONFIG)
        .envs(SAFE_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for name in REPOSITORY_ENV {
        command.env_remove(name);
    }
    command
}

/// Runs `git <args>` in `dir` and returns what it printed, or `None` when it
/// failed or printed more than [`MAX_INDEXED_BYTES`].
fn git(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = safe_git(dir);
    let command = command.arg("--literal-pathspecs").args(args);
    let mut child = command.stdout(Stdio::piped()).spawn().ok()?;
    let mut output = Vec::new();
    let read = child
        .stdout
        .take()?
        .take(MAX_INDEXED_BYTES + 1)
        .read_to_end(&mut output);
    if read.is_err() || output.len() as u64 > MAX_INDEXED_BYTES {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    child.wait().ok()?.success().then_some(output)
}

/// What the index holds for the file at `path`.
pub(super) fn read(path: &Path) -> Base {
    // A link into a repository is compared as the file it leads to.
    let resolved = path.canonicalize();
    let path = resolved.as_deref().unwrap_or(path);
    if is_git_internal(path) {
        return Base::Nothing;
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return Base::Nothing;
    };
    let Some(staged) = git(dir, &["ls-files", "--stage", "-z", "--", name]) else {
        return Base::Nothing;
    };
    if staged.is_empty() {
        let args = [
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            name,
        ];
        return match git(dir, &args) {
            Some(listed) if !listed.is_empty() => Base::Untracked,
            _ => Base::Nothing,
        };
    }
    // `<mode> <object> <stage>\t<name>`; a stage above 0 is a conflict.
    let entry = String::from_utf8_lossy(&staged);
    let mut fields = entry.split_ascii_whitespace();
    let (Some(mode), Some(object), Some("0")) = (fields.next(), fields.next(), fields.next())
    else {
        return Base::Nothing;
    };
    if !FILE_MODES.contains(&mode) {
        return Base::Nothing;
    }
    match git(dir, &["cat-file", "blob", object]) {
        Some(blob) => Base::Indexed(String::from_utf8_lossy(&blob).into_owned()),
        None => Base::Nothing,
    }
}
