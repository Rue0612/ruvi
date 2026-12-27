//! Whether Git ignores a file: it has no copy of it, so what happens to the
//! file can't be undone there.

use std::path::Path;

use crate::git_signs::safe_git;

/// Whether Git ignores the file at `path`; `None` when that can't be known.
/// A tracked file isn't ignored, whatever the rules say, and nothing is
/// outside a repository.
#[must_use]
pub fn is_ignored(path: &Path) -> Option<bool> {
    let in_repository = |folder: &Path| folder.join(".git").symlink_metadata().is_ok();
    if !path.ancestors().skip(1).any(in_repository) {
        return Some(false);
    }
    let mut git = safe_git(path.parent()?);
    // `./` keeps Git from reading a leading `:` as pathspec magic.
    git.args(["check-ignore", "--quiet", "--"])
        .arg(Path::new(".").join(path.file_name()?));
    match git.status().ok()?.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

#[cfg(test)]
#[path = "git_ignored_tests.rs"]
mod tests;
