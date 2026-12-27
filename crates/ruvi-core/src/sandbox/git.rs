//! The `git-write` rules: which parts of the project's git repository a
//! plugin may change (`:help plugin-sandbox`).
//!
//! `git-write` is an allow list, not a deny list. Git reads code to run from
//! many places in a git directory: `hooks/`, `config` (`core.hooksPath`,
//! `core.fsmonitor`, `core.pager`), `config.worktree`, the hooks and config
//! of submodules in `modules/`, and `commondir`, a file that moves the whole
//! repository (and so its config and hooks) somewhere else. Protecting a
//! list of such paths misses the next one, so the plugin may only write the
//! directories that hold data: [`GIT_WRITABLE_DIRS`]. Everything else in the
//! git directory stays read-only. This works with Landlock alone, which can
//! only allow, and bubblewrap mounts the same layout.
//!
//! `worktrees/` stays read-only too. It has one record for each linked
//! worktree, and a record can send Git to another `commondir`. The user's
//! worktrees have theirs there, and nothing in a record proves who made it.
//! `logs/` is only read as well: the user's Git writes there. So a plugin
//! keeps the records of its own worktrees, and its logs, in its data
//! directory, in a git directory that shares this one's data (`:help
//! plugin-sandbox`, decision 0072).
//!
//! This is what a harness needs (decision 0008): commits, and worktrees of
//! its own. Git cannot delete a branch this way, because it rewrites
//! `packed-refs` in the git directory itself to do that.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::untrusted::read_untrusted;
use super::{GIT_DIR, ProjectRoot, SandboxPolicy};
use crate::plugin_api::Capability;

/// Directories of the common git directory that `git-write` makes writable:
/// the object store, the refs and, for repositories that use it, the reftable
/// store. No link can be made in them ([`SandboxPolicy::no_links`]): Git would
/// follow it.
pub const GIT_WRITABLE_DIRS: &[&str] = &["objects", "refs", "reftable"];
/// The directory of the common git directory that holds one record for each
/// linked worktree. `git-write` never opens it.
pub const GIT_WORKTREES_DIR: &str = "worktrees";
/// File in a git directory that points to the common git directory.
const COMMONDIR_FILE: &str = "commondir";
/// File in a worktree admin directory that points back to the worktree's
/// `.git` file.
const GITDIR_FILE: &str = "gitdir";
/// Prefix of the line in a linked worktree's `.git` file.
const GITDIR_PREFIX: &str = "gitdir:";
/// Files and directories every git directory has.
const GIT_HEAD_FILE: &str = "HEAD";
const GIT_OBJECTS_DIR: &str = "objects";

/// Where the git repository of a project lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitDirs {
    /// The common git directory: `<root>/.git`, or the main repository's
    /// `.git` when the project is a linked worktree.
    pub common: PathBuf,
}

impl GitDirs {
    /// The git directories of the project at `root`, or `None` when `root`
    /// is not a git repository or its `.git` does not check out. A linked
    /// worktree (a `.git` file) is followed to the main repository only when
    /// both ends agree: the admin directory lies in the common directory's
    /// `worktrees/` and points back to this `.git` file. A `.git` directory
    /// that itself has a `commondir` file is refused. The paths are real ones.
    #[must_use]
    pub fn find(root: &ProjectRoot) -> Option<Self> {
        let root = root.real();
        let dot_git = root.join(GIT_DIR);
        let meta = std::fs::symlink_metadata(&dot_git).ok()?;
        let common = if meta.is_dir() {
            dot_git
        } else {
            linked_common_dir(root, &dot_git)?
        };
        let is_git_dir = common.join(GIT_HEAD_FILE).is_file()
            && common.join(GIT_OBJECTS_DIR).is_dir()
            && !common.join(COMMONDIR_FILE).exists();
        is_git_dir.then_some(Self { common })
    }

    /// The folder of the repository: the one with the `.git` directory, or the
    /// common directory itself when it has another name.
    #[must_use]
    pub fn repository(&self) -> &Path {
        let named = self.common.file_name() == Some(OsStr::new(GIT_DIR));
        let parent = self.common.parent().filter(|_| named);
        parent.unwrap_or(&self.common)
    }
}

/// Applies `project-read`, `project-write` and `git-write` rules for `root`.
pub(super) fn apply_project_rules(
    policy: &mut SandboxPolicy,
    project: &ProjectRoot,
    git: Option<GitDirs>,
    granted: &[Capability],
) {
    let root = project.path();
    let project_write = granted.contains(&Capability::ProjectWrite);
    if project_write {
        policy.write.push(root.to_path_buf());
    } else if granted.contains(&Capability::ProjectRead) {
        policy.read.push(root.to_path_buf());
    }
    if granted.contains(&Capability::GitWrite) {
        apply_git_write_rules(policy, project, git, project_write);
    } else if project_write {
        policy.protected.push(root.join(GIT_DIR));
    }
}

/// Applies `git-write` for `project`, whose repository is `git`.
fn apply_git_write_rules(
    policy: &mut SandboxPolicy,
    project: &ProjectRoot,
    git: Option<GitDirs>,
    project_write: bool,
) {
    let root = project.path();
    let Some(mut dirs) = git else {
        if project_write {
            policy.protected.push(root.join(GIT_DIR));
        }
        return;
    };
    // Inside bubblewrap only the path the plugin knows exists.
    if let Ok(below) = dirs.common.strip_prefix(project.real()) {
        dirs.common = root.join(below);
    }
    if project_write {
        // A linked worktree's `.git` file says where its repository is.
        policy.protected.push(root.join(GIT_DIR));
    }
    policy.read.push(dirs.common.clone());
    policy.protected.push(dirs.common.clone());
    for dir in GIT_WRITABLE_DIRS {
        policy.write.push(dirs.common.join(dir));
        policy.no_links.push(dirs.common.join(dir));
    }
}

/// The common directory of the linked worktree whose `.git` file is
/// `dot_git`, when its admin directory and that file point at each other.
fn linked_common_dir(root: &Path, dot_git: &Path) -> Option<PathBuf> {
    let content = read_untrusted(dot_git)?;
    let target = content.lines().next()?.strip_prefix(GITDIR_PREFIX)?.trim();
    let admin = std::fs::canonicalize(root.join(target)).ok()?;
    let common =
        std::fs::canonicalize(admin.join(read_pointer(&admin.join(COMMONDIR_FILE))?)).ok()?;
    let back = admin.join(read_pointer(&admin.join(GITDIR_FILE))?);
    // A git directory that borrows its data through a link is no repository:
    // the data is another's.
    let has_data =
        std::fs::symlink_metadata(common.join(GIT_OBJECTS_DIR)).is_ok_and(|meta| meta.is_dir());
    // `root` is a real path, so this is about the folder, not about what its
    // `.git` is right now.
    let agrees = has_data
        && admin.parent() == Some(common.join(GIT_WORKTREES_DIR).as_path())
        && back.file_name() == dot_git.file_name()
        && std::fs::canonicalize(back.parent()?).ok()? == root;
    agrees.then_some(common)
}

/// The first line of a git pointer file (`commondir`, `gitdir`), trimmed.
fn read_pointer(file: &Path) -> Option<PathBuf> {
    let content = read_untrusted(file)?;
    let line = content.lines().next()?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

#[cfg(test)]
#[path = "../sandbox_git_tests.rs"]
mod tests;
