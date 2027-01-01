//! What a sending asks the project, which it only reads.

use std::path::Path;
use std::time::Instant;

use super::git::MAX_BYTES;
use super::settings::Settings;
use crate::git_signs::safe_git;
use crate::timed::{run_until, run_until_with_input};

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

/// The ignore-file configurations to check: the project's own rules, plus the
/// user's hidden ignore list only when the project overrides `core.excludesFile`.
pub(super) fn ignore_lists(settings: &Settings) -> Vec<Option<String>> {
    let mut lists = vec![None];
    if let Some(list) = &settings.hidden_ignores {
        lists.push(Some(format!("core.excludesFile={list}")));
    }
    lists
}

/// Returns the first path in `paths` that the project at `root` keeps out of
/// its commits, or that the user does with a list that the project hides.
pub(super) fn check_ignored(
    root: &Path,
    paths: &[&str],
    settings: &Settings,
    deadline: Instant,
) -> Result<Option<String>, String> {
    if paths.is_empty() {
        return Ok(None);
    }
    // `./` keeps a name that begins with `:` from meaning something else.
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(b"./");
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    for list in ignore_lists(settings) {
        let mut command = safe_git(root);
        if let Some(list) = list {
            command.args(["-c", &list]);
        }
        command.args(["check-ignore", "--stdin", "-z"]);
        let result = run_until_with_input(command, input.clone(), MAX_BYTES, deadline);
        match result {
            Ok((status, said)) if status.code() == Some(0) => {
                let first = said
                    .split(|&byte| byte == 0)
                    .find(|entry| !entry.is_empty())
                    .ok_or_else(|| "can't be checked against .gitignore".to_owned())?;
                let first = String::from_utf8_lossy(first);
                let path = first.strip_prefix("./").unwrap_or(&first);
                return Ok(Some(path.to_owned()));
            }
            Ok((status, _)) if status.code() == Some(1) => {}
            _ => return Err("can't be checked against .gitignore".to_owned()),
        }
    }
    Ok(None)
}

#[cfg(test)]
pub(super) fn is_ignored(
    root: &Path,
    path: &str,
    settings: &Settings,
    deadline: Instant,
) -> Result<bool, String> {
    check_ignored(root, &[path], settings, deadline).map(|found| found.is_some())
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
