//! Where the Git repository of a project is. No capability lets a plugin
//! change it (decision 0072).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::untrusted::read_untrusted;
use super::{GIT_DIR, ProjectRoot};

/// The directory of the common git directory that holds one admin directory
/// per linked worktree.
const GIT_WORKTREES_DIR: &str = "worktrees";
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

/// The common directory of the linked worktree whose `.git` file is
/// `dot_git`, when its admin directory and that file point at each other.
fn linked_common_dir(root: &Path, dot_git: &Path) -> Option<PathBuf> {
    let content = read_untrusted(dot_git)?;
    let target = content.lines().next()?.strip_prefix(GITDIR_PREFIX)?.trim();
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

/// The first line of a git pointer file (`commondir`, `gitdir`), trimmed.
fn read_pointer(file: &Path) -> Option<PathBuf> {
    let content = read_untrusted(file)?;
    let line = content.lines().next()?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

#[cfg(test)]
#[path = "../sandbox_git_tests.rs"]
mod tests;
