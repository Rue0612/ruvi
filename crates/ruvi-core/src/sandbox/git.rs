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
//! What this allows is what a harness needs (decision 0008): `git worktree
//! add`, commits, `git worktree lock` and `remove` in the plugin's own
//! worktrees. Git cannot delete a branch this way, because it rewrites
//! `packed-refs` in the git directory itself to do that.
//!
//! Inside `worktrees/`, the admin directories of the user's own linked
//! worktrees stay read-only too (their `commondir` would redirect those
//! worktrees just like the main one). Only bubblewrap can carve them out of
//! the writable `worktrees/`; [`super::SandboxReport::warning`] says so.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::untrusted::read_untrusted;
use super::{GIT_DIR, ProjectRoot, SandboxPolicy};
use crate::plugin_api::Capability;

/// Directories of the common git directory that `git-write` makes writable:
/// the object store, the refs and their logs, the admin directories of
/// linked worktrees and, for repositories that use it, the reftable store.
pub const GIT_WRITABLE_DIRS: &[&str] = &["objects", "refs", "logs", "worktrees", "reftable"];
/// The directory of the common git directory that holds one admin directory
/// per linked worktree. Ruvi creates it before a `git-write` plugin starts,
/// because the plugin cannot create it in the read-only git directory.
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

    /// The directory that holds the linked worktrees' admin directories.
    #[must_use]
    pub fn worktrees(&self) -> PathBuf {
        self.common.join(GIT_WORKTREES_DIR)
    }

    /// The folder of the repository: the one with the `.git` directory, or the
    /// common directory itself when it has another name. For a submodule, whose
    /// data is in the `.git` of the repository around it, that one's folder.
    #[must_use]
    pub fn repository(&self) -> &Path {
        let named = |dir: &&Path| dir.file_name() == Some(OsStr::new(GIT_DIR));
        let outermost = self.common.ancestors().filter(named).last();
        outermost.and_then(Path::parent).unwrap_or(&self.common)
    }
}

/// Whether `project`, whose repository is `git`, is in Git's own data, such as
/// a bare repository or a `.git`. With `writes` also when it holds that data
/// where only its `.git` file says: Git runs programs that it names.
pub(crate) fn is_git_data(project: &ProjectRoot, git: Option<&GitDirs>, writes: bool) -> bool {
    const GIT_REFS_DIR: &str = "refs";
    let root = project.real();
    let is_data = |dir: &Path| {
        let has = |name: &str| dir.join(name).symlink_metadata().is_ok();
        [GIT_HEAD_FILE, GIT_OBJECTS_DIR, GIT_REFS_DIR]
            .into_iter()
            .all(has)
    };
    if git.is_some() {
        // A worktree can be next to its repository's data.
        return is_data(root);
    }
    let holds_data = || {
        let pointer = read_untrusted(&root.join(GIT_DIR));
        let target = pointer.as_deref().and_then(pointed);
        let real = target.and_then(|dir| std::fs::canonicalize(root.join(dir)).ok());
        real.is_some_and(|dir| dir.starts_with(root))
    };
    root.ancestors().any(is_data) || (writes && holds_data())
}

/// Where the text of a `.git` file points.
fn pointed(text: &str) -> Option<&str> {
    let first = text.lines().next()?;
    Some(first.strip_prefix(GITDIR_PREFIX)?.trim())
}

/// Creates the common git directory's `worktrees/` for a `git-write`
/// plugin, which cannot create it itself. Does nothing outside a git
/// repository.
///
/// # Errors
///
/// When the directory cannot be created.
pub fn prepare_git_write(root: &ProjectRoot) -> std::io::Result<()> {
    match GitDirs::find(root) {
        Some(dirs) => std::fs::create_dir_all(dirs.worktrees()),
        None => Ok(()),
    }
}

/// Applies `project-read`, `project-write` and `git-write` rules for `root`.
pub(super) fn apply_project_rules(
    policy: &mut SandboxPolicy,
    project: &ProjectRoot,
    git: Option<GitDirs>,
    data_dir: &Path,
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
        apply_git_write_rules(policy, project, git, data_dir, project_write);
    } else if project_write {
        policy.protected.push(root.join(GIT_DIR));
    }
}

/// Applies `git-write` for `project`, whose repository is `git`. `data_dir` is the
/// plugin's data directory: worktrees checked out there are the plugin's
/// own and stay writable.
fn apply_git_write_rules(
    policy: &mut SandboxPolicy,
    project: &ProjectRoot,
    git: Option<GitDirs>,
    data_dir: &Path,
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
    }
    policy
        .protected
        .extend(foreign_worktree_admin_dirs(&dirs.worktrees(), data_dir));
}

/// The common directory of the linked worktree whose `.git` file is
/// `dot_git`, when its admin directory and that file point at each other.
fn linked_common_dir(root: &Path, dot_git: &Path) -> Option<PathBuf> {
    let content = read_untrusted(dot_git)?;
    let target = pointed(&content)?;
    let admin = std::fs::canonicalize(root.join(target)).ok()?;
    let common =
        std::fs::canonicalize(admin.join(read_pointer(&admin.join(COMMONDIR_FILE))?)).ok()?;
    let back = admin.join(read_pointer(&admin.join(GITDIR_FILE))?);
    // `root` is a real path, so this is about the folder, not about what its
    // `.git` is right now.
    let agrees = admin.parent() == Some(common.join(GIT_WORKTREES_DIR).as_path())
        && back.file_name() == dot_git.file_name()
        && std::fs::canonicalize(back.parent()?).ok()? == root;
    agrees.then_some(common)
}

/// The admin directories in `worktrees` that belong to worktrees outside
/// `data_dir`: the user's own, kept read-only.
fn foreign_worktree_admin_dirs(worktrees: &Path, data_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(worktrees) else {
        return Vec::new();
    };
    let data_dir = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|admin| std::fs::symlink_metadata(admin).is_ok_and(|m| m.is_dir()))
        .filter(|admin| {
            // A checkout that is gone (prunable) has no canonical path.
            let checkout = read_pointer(&admin.join(GITDIR_FILE))
                .map(|p| std::fs::canonicalize(&p).unwrap_or(p));
            !checkout.is_some_and(|p| p.starts_with(&data_dir))
        })
        .collect()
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
