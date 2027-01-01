//! Where the Git repository of a project is. No capability lets a plugin
//! change it (decision 0072).

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

use super::untrusted::read_untrusted;
use super::way::{follow, on_disk};
use super::{GIT_DIR, ProjectRoot, Refused, SandboxPolicy};
use crate::plugin_api::Capability;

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
const GIT_REFS_DIR: &str = "refs";
/// The folders of a git directory. Git reads them, or what is in them.
const GIT_FOLDERS: [&str; 10] = [
    GIT_OBJECTS_DIR,
    GIT_REFS_DIR,
    GIT_WORKTREES_DIR,
    "branches",
    "hooks",
    "info",
    "logs",
    "modules",
    "remotes",
    "rr-cache",
];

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
        Self::from_common(common)
    }

    /// The git directories of a linked worktree whose canonical root is `root`,
    /// or `None` when `root/.git` is not a verified linked-worktree pointer.
    #[must_use]
    pub(crate) fn find_linked_worktree(root: &Path) -> Option<Self> {
        let dot_git = root.join(GIT_DIR);
        let common = linked_common_dir(root, &dot_git)?;
        Self::from_common(common)
    }

    fn from_common(common: PathBuf) -> Option<Self> {
        let is_git_dir = common.join(GIT_HEAD_FILE).is_file()
            && common.join(GIT_OBJECTS_DIR).is_dir()
            && !common.join(COMMONDIR_FILE).exists();
        is_git_dir.then_some(Self { common })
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
    let root = project.real();
    let is_data = |dir: &Path| {
        let has = |name: &str| dir.join(name).symlink_metadata().is_ok();
        [GIT_HEAD_FILE, GIT_OBJECTS_DIR, GIT_REFS_DIR]
            .into_iter()
            .all(has)
    };
    if let Some(git) = git {
        // A worktree can be next to its repository's data, but not in it.
        let below = root.strip_prefix(&git.common).ok();
        let first = below.and_then(|below| below.components().next());
        let is_folder = |first: Component| {
            let is = |name: &&str| first.as_os_str().eq_ignore_ascii_case(name);
            GIT_FOLDERS.iter().any(is)
        };
        return is_data(root) || first.is_some_and(is_folder);
    }
    let holds_data = || {
        let pointer = read_untrusted(&root.join(GIT_DIR));
        let target = pointer.as_deref().and_then(pointed);
        let real = target.and_then(|dir| std::fs::canonicalize(root.join(dir)).ok());
        real.is_some_and(|dir| dir.starts_with(root))
    };
    root.ancestors().any(is_data) || (writes && holds_data())
}

/// Whether a plugin that writes `project`, whose repository is `git`, could
/// change Git's data, or put other data where the user's Git looks for it.
/// What isn't clear counts as such a place.
fn opens_git_data(project: &ProjectRoot, git: Option<&GitDirs>) -> bool {
    let root = project.real();
    let dot_git = root.join(GIT_DIR);
    if is_git_data(project, git, true) {
        return true;
    }
    let Ok(meta) = dot_git.symlink_metadata() else {
        // It has no repository.
        return false;
    };
    // Only the first level of the project can be kept: deeper, bubblewrap
    // keeps the data read-only, but the plugin could move the folder around it.
    let inside = git.map(|git| git.common.as_path());
    let inside = inside.filter(|common| common.starts_with(root));
    if inside.is_some_and(|common| common.parent() != Some(root)) {
        return true;
    }
    let kept = if meta.is_dir() {
        is_kept(root, &dot_git, Some(&dot_git))
    } else {
        let target = target_for_git(&dot_git, "gitdir: ").map(|target| root.join(target));
        target.is_some_and(|dir| is_kept(root, &dir, inside))
    };
    !kept
}

/// Whether nothing that a plugin can write in the project at `root` decides
/// what Git finds in `written`, a directory of Git, or in the common one that
/// it leads to. In the project only `kept` can't be changed.
fn is_kept(root: &Path, written: &Path, kept: Option<&Path>) -> bool {
    let is_apart = |dir: &Path| !goes_through(root, dir, kept) && !has_open_link(root, dir, kept);
    let commondir = written.join(COMMONDIR_FILE);
    let leads_on = commondir.symlink_metadata().is_ok();
    let common = target_for_git(&commondir, "").map(|target| written.join(target));
    is_apart(written) && (!leads_on || common.is_some_and(|dir| is_apart(&dir)))
}

/// Where Git goes for `file`, whose text is `prefix` and a path. `None` when
/// Git could read it in another way than Ruvi.
fn target_for_git(file: &Path, prefix: &str) -> Option<String> {
    let text = read_untrusted(file)?;
    let target = text.strip_prefix(prefix)?.trim_end_matches(['\n', '\r']);
    let plain = target == target.trim() && !target.contains(['\n', '\r']);
    (plain && !target.is_empty()).then(|| target.to_owned())
}

/// Whether the way along `written`, with every link on it, passes a name in
/// the project at `root` that a plugin could replace, or doesn't end. `kept`
/// is the repository in the project, which it can't change. A way through
/// `/proc` can lead Git elsewhere than Ruvi, so it counts too.
fn goes_through(root: &Path, written: &Path, kept: Option<&Path>) -> bool {
    let way = follow(written);
    let is_open = |step: &PathBuf| {
        let (Some(around), Some(name)) = (step.parent(), step.file_name()) else {
            return false;
        };
        let around = on_disk(around.to_path_buf());
        let is_kept = kept.is_some_and(|kept| around.join(name).starts_with(kept));
        step.starts_with("/proc") || (around.starts_with(root) && !is_kept)
    };
    !way.ends || way.steps.iter().any(is_open)
}

/// Whether something directly in `dir`, Git's data, is a link that
/// [`goes_through`] the project at `root`, or `dir` can't be looked at. A
/// folder that doesn't exist has nothing in it.
fn has_open_link(root: &Path, dir: &Path, kept: Option<&Path>) -> bool {
    let opens = |entry: std::io::Result<std::fs::DirEntry>| {
        entry.map_or(true, |entry| {
            entry.file_type().map_or(true, |kind| kind.is_symlink())
                && goes_through(root, &entry.path(), kept)
        })
    };
    match std::fs::read_dir(dir) {
        Ok(mut entries) => entries.any(opens),
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

/// The single non-empty line of a pointer file, refusing NUL bytes and extra
/// non-empty lines.
fn single_line(text: &str) -> Option<&str> {
    if text.contains('\0') {
        return None;
    }
    let mut non_empty = text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| !line.is_empty());
    let first = non_empty.next()?;
    non_empty.next().is_none().then_some(first)
}

/// Where the text of a `.git` file points.
fn pointed(text: &str) -> Option<&str> {
    let target = single_line(text)?.strip_prefix(GITDIR_PREFIX)?.trim();
    (!target.is_empty()).then_some(target)
}

/// Applies `project-read` and `project-write` for `project`, whose repository
/// is `git`. Its `.git` is never written, nor the repository when a linked
/// worktree holds it.
///
/// # Errors
/// [`Refused::GitData`] for `project-write` when Git's data can't be kept.
pub(super) fn apply_project_rules(
    policy: &mut SandboxPolicy,
    project: &ProjectRoot,
    git: Option<&GitDirs>,
    granted: &[Capability],
) -> Result<(), Refused> {
    let root = project.path();
    if granted.contains(&Capability::ProjectWrite) {
        if opens_git_data(project, git) {
            return Err(Refused::GitData);
        }
        policy.write.push(root.to_path_buf());
        policy.protected.push(root.join(GIT_DIR));
        // Inside bubblewrap only the path the plugin knows exists.
        let below = git.and_then(|git| git.common.strip_prefix(project.real()).ok());
        policy.protected.extend(below.map(|below| root.join(below)));
    } else if granted.contains(&Capability::ProjectRead) {
        policy.read.push(root.to_path_buf());
    }
    Ok(())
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

/// The single non-empty line of a git pointer file (`commondir`, `gitdir`),
/// trimmed.
fn read_pointer(file: &Path) -> Option<PathBuf> {
    let content = read_untrusted(file)?;
    let line = single_line(&content)?.trim();
    (!line.is_empty()).then(|| PathBuf::from(line))
}

#[cfg(test)]
#[path = "../sandbox_git_tests.rs"]
mod tests;
