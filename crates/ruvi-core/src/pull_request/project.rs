//! What a sending asks the project, which it only reads.

use std::path::Path;
use std::time::Instant;

use super::git::MAX_BYTES;
use super::settings::Settings;
use crate::git_signs::safe_git;
use crate::timed::run_until;

/// What `git <args>` prints in the project at `dir`, without the last line
/// break. It only reads. `None` when it fails.
pub(super) fn project_git(dir: &Path, args: &[&str], deadline: Instant) -> Option<String> {
    let mut command = safe_git(dir);
    command.args(args);
    let (status, said) = run_until(command, MAX_BYTES, deadline).ok()?;
    let said = String::from_utf8(said).ok()?;
    let said = said.strip_suffix('\n').unwrap_or(&said);
    (status.success() && !said.is_empty()).then(|| said.to_owned())
}

/// Whether the project at `root` keeps `path` out of its commits, or the user
/// does with a list that the project hides.
pub(super) fn is_ignored(
    root: &Path,
    path: &str,
    settings: &Settings,
    deadline: Instant,
) -> Result<bool, String> {
    let hidden = settings.hidden_ignores.as_ref();
    let hidden = hidden.map(|list| format!("core.excludesFile={list}"));
    for list in [None, hidden] {
        let mut command = safe_git(root);
        if let Some(list) = list {
            command.args(["-c", &list]);
        }
        // `./` keeps a name that begins with `:` from meaning something else.
        let path = format!("./{path}");
        command.args(["check-ignore", "--quiet", "--", &path]);
        let status = run_until(command, MAX_BYTES, deadline).map(|(status, _)| status.code());
        match status {
            Ok(Some(0)) => return Ok(true),
            Ok(Some(1)) => {}
            _ => return Err("can't be checked against .gitignore".to_owned()),
        }
    }
    Ok(false)
}

/// Checks that Git keeps `paths` of the project at `root` as they are.
pub(super) fn check_filters(root: &Path, paths: &[&str], deadline: Instant) -> Result<(), String> {
    let mut command = safe_git(root);
    command
        .args(["check-attr", "-z", "filter", "--"])
        .args(paths);
    match run_until(command, MAX_BYTES, deadline) {
        Ok((status, said)) if status.success() => no_filter(&said),
        _ => Err("Git's attributes can't be read".to_owned()),
    }
}

/// `said` is a path, `filter` and its value, each ended by a NUL.
pub(super) fn no_filter(said: &[u8]) -> Result<(), String> {
    let said = String::from_utf8_lossy(said);
    let fields: Vec<_> = said.split_terminator('\0').collect();
    let filtered = |entry: &&[&str]| !matches!(entry, [_, _, "unspecified" | "unset"]);
    match fields.chunks(3).find(filtered) {
        None => Ok(()),
        // It can encrypt the file, and Ruvi runs no program of a project.
        Some(entry) => Err(format!(
            "{} goes through the Git filter `{}`, which Ruvi doesn't run: commit it yourself",
            entry.first().unwrap_or(&""),
            entry.last().unwrap_or(&"")
        )),
    }
}
