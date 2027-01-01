//! What a sending asks the project, which it only reads.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::git::MAX_BYTES;
use super::settings::Settings;
use super::{REMOTE, USUAL_BASES};
use crate::git_signs::safe_git;
use crate::timed::run_until;

/// The root of the project that `folder` is in, without links, and its Git
/// directory. `None` when its configuration puts the files anywhere but beside
/// its repository, or in a place without `folder`: the paths in the commit
/// would not be those that the user knows.
pub(super) fn root_of(folder: &Path, deadline: Instant) -> Option<(PathBuf, PathBuf)> {
    let said = project_git(
        folder,
        &["rev-parse", "--show-toplevel", "--absolute-git-dir"],
        deadline,
    )?;
    let (root_raw, folder_git_dir) = said.split_once('\n')?;
    if folder_git_dir.is_empty() {
        return None;
    }
    let root = PathBuf::from(root_raw).canonicalize().ok()?;
    let canonical_folder = folder.canonicalize().ok()?;
    if !canonical_folder.starts_with(&root) || !root.join(".git").exists() {
        return None;
    }
    if canonical_folder != root {
        let root_git_dir = project_git(&root, &["rev-parse", "--absolute-git-dir"], deadline)?;
        if root_git_dir != folder_git_dir {
            return None;
        }
    }
    Some((root, PathBuf::from(folder_git_dir)))
}

/// The default branch of [`REMOTE`] in `folder`, resolved in a single
/// `git for-each-ref` call covering `HEAD`, `main`, and `master`.
pub(super) fn base_of(folder: &Path, git_dir: &Path, deadline: Instant) -> Option<String> {
    let tracked = format!("refs/remotes/{REMOTE}/");
    let head_ref = format!("{tracked}HEAD");
    let main_ref = format!("{tracked}{}", USUAL_BASES[0]);
    let master_ref = format!("{tracked}{}", USUAL_BASES[1]);
    let listed = project_git(
        folder,
        &[
            "for-each-ref",
            "--format=%(refname)\t%(symref)",
            &head_ref,
            &main_ref,
            &master_ref,
        ],
        deadline,
    );
    let mut present = Vec::new();
    if let Some(listed) = &listed {
        for line in listed.lines() {
            let (refname, symref) = line.split_once('\t').unwrap_or((line, ""));
            if refname == head_ref
                && let Some(branch) = symref.strip_prefix(&tracked)
            {
                return Some(branch.to_owned());
            }
            present.push(refname);
        }
    }
    // `for-each-ref` skips dangling symbolic refs; check the loose ref file
    // directly so explicit `origin/HEAD` targets still take precedence.
    if let Some(branch) = loose_symref(git_dir, &head_ref, &tracked) {
        return Some(branch);
    }
    USUAL_BASES
        .into_iter()
        .find(|name| {
            present
                .iter()
                .any(|refname| *refname == format!("{tracked}{name}"))
        })
        .map(str::to_owned)
}

/// Reads a loose symbolic ref file under `git_dir` (bounded to 512 bytes) and
/// returns its branch name when it points inside `tracked`.
fn loose_symref(git_dir: &Path, head_ref: &str, tracked: &str) -> Option<String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(git_dir.join(head_ref)).ok()?;
    let mut buf = [0_u8; 512];
    let n = file.read(&mut buf).ok()?;
    let text = std::str::from_utf8(&buf[..n]).ok()?;
    let target = text.trim_end_matches(['\r', '\n']).strip_prefix("ref: ")?;
    target.strip_prefix(tracked).map(str::to_owned)
}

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
