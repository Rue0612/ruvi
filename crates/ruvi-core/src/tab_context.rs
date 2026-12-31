//! Per-tab root context, verified git worktree resolution, and tab root boundary validation.
//!
//! Tabs created by plugins (`tab/open`) can point the file tree, picker, and LSP
//! at a directory other than the editor's initial project root (for example, an
//! agent's git worktree). Storing [`TabContext`] in a sidecar [`TabContextMap`]
//! keyed by [`TabId`] keeps [`crate::layout`] untouched and decouples tab
//! metadata from window layout operations.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::editor::TabId;
use crate::sandbox::{GIT_DIR, GitDirs, lead_plugin, metadata_without_links};

/// Maximum ancestor directories walked when searching for a worktree `.git` file.
const MAX_ANCESTOR_DEPTH: usize = 128;

/// Root directory and metadata associated with a single editor tabpage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabContext {
    /// Canonicalized root directory for this tab (file tree, picker, and LSP).
    pub root: PathBuf,
    /// Optional custom tab label displayed in the tabline.
    pub title: Option<String>,
    /// External plugin that opened this tab, if any.
    pub owner_plugin: Option<String>,
}

/// Sidecar map associating open [`TabId`]s with their [`TabContext`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabContextMap {
    entries: BTreeMap<TabId, TabContext>,
}

impl TabContextMap {
    /// Creates an empty map.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// Associates `ctx` with `tab`, returning any previous context for that tab.
    pub fn insert(&mut self, tab: TabId, ctx: TabContext) -> Option<TabContext> {
        self.entries.insert(tab, ctx)
    }

    /// Returns the context for `tab`, if one is recorded.
    #[must_use]
    pub fn get(&self, tab: TabId) -> Option<&TabContext> {
        self.entries.get(&tab)
    }

    /// Removes and returns the context for `tab`, if present.
    pub fn remove(&mut self, tab: TabId) -> Option<TabContext> {
        self.entries.remove(&tab)
    }

    /// Returns `true` when `tab` has a recorded context.
    #[must_use]
    pub fn contains(&self, tab: TabId) -> bool {
        self.entries.contains_key(&tab)
    }

    /// Returns `true` when no tab contexts are recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the number of recorded tab contexts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Iterates over all `(TabId, &TabContext)` entries in `TabId` order.
    pub fn iter(&self) -> impl Iterator<Item = (TabId, &TabContext)> {
        self.entries.iter().map(|(&id, ctx)| (id, ctx))
    }

    /// Retains only entries for which `keep` returns `true`.
    pub fn retain<F: FnMut(TabId, &TabContext) -> bool>(&mut self, mut keep: F) {
        self.entries.retain(|&id, ctx| keep(id, ctx));
    }

    /// Returns the root for `active_tab`, or `default_root` if `active_tab` has
    /// no recorded context.
    #[must_use]
    pub fn effective_root<'a>(&'a self, active_tab: TabId, default_root: &'a Path) -> &'a Path {
        self.entries
            .get(&active_tab)
            .map_or(default_root, |ctx| ctx.root.as_path())
    }

    /// Returns the custom title for `tab`, if one is set.
    #[must_use]
    pub fn title(&self, tab: TabId) -> Option<&str> {
        self.entries.get(&tab)?.title.as_deref()
    }

    /// Removes all contexts owned by `plugin` and returns their [`TabId`]s.
    pub fn remove_by_owner(&mut self, plugin: &str) -> Vec<TabId> {
        let mut removed = Vec::new();
        self.entries.retain(|&id, ctx| {
            let owned = ctx.owner_plugin.as_deref() == Some(plugin);
            if owned {
                removed.push(id);
            }
            !owned
        });
        removed
    }
}

/// Why [`validate_tab_root`] rejected a candidate directory.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum TabRootError {
    /// The candidate path is empty, does not exist, or is not a directory.
    #[error("tab root does not exist or is not a directory: {0}")]
    NotADirectory(PathBuf),
    /// The candidate directory is outside the plugin's allowed root boundaries,
    /// whether it exists or not.
    #[error("tab root is outside allowed boundaries: {0}")]
    PermissionDenied(PathBuf),
}

/// Whether the resolved path `real` is `root` or in it. `root` is resolved
/// too; an empty one holds nothing.
#[must_use]
pub fn is_inside(real: &Path, root: &Path) -> bool {
    root.is_absolute() && real.starts_with(root)
}

/// Validates a candidate directory for `tab/open` and returns its real path.
///
/// `project_root` and `plugin_data_dir` are real paths, resolved once and
/// never again here: what they lead to now doesn't count (decision 0070).
/// Relative paths are resolved against `project_root`. The real
/// directory is allowed if and only if it is:
/// - inside `plugin_data_dir`,
/// - inside `project_root`, or
/// - `can_access_worktrees` is `true` (the plugin holds
///   `ProjectRead`) and [`resolve_worktree_main_root`] resolves the directory
///   to the canonical `project_root`.
pub fn validate_tab_root(
    candidate: &Path,
    project_root: &Path,
    plugin_data_dir: &Path,
    can_access_worktrees: bool,
) -> Result<PathBuf, TabRootError> {
    if candidate.as_os_str().is_empty() {
        return Err(TabRootError::NotADirectory(candidate.to_path_buf()));
    }
    let resolved = if candidate.is_relative() {
        project_root.join(candidate)
    } else {
        candidate.to_path_buf()
    };
    let inside = |real: &Path| {
        let roots = [plugin_data_dir, project_root];
        roots.iter().any(|root| is_inside(real, root))
    };
    let worktree = |real: &Path| {
        can_access_worktrees && resolve_worktree_main_root(real).as_deref() == Some(project_root)
    };
    // The answer names only what the plugin gave, not where that leads.
    let real = lead_plugin(&resolved, &inside)
        .map(|led| led.real)
        .filter(|real| inside(real) || worktree(real))
        .ok_or_else(|| TabRootError::PermissionDenied(candidate.to_path_buf()))?;
    if !metadata_without_links(&real).is_ok_and(|meta| meta.is_dir()) {
        return Err(TabRootError::NotADirectory(candidate.to_path_buf()));
    }
    Ok(real)
}

/// Resolves the canonical main repository root for a verified git worktree `dir`.
///
/// Walks ancestors of `dir` to the nearest `.git` entry without spawning `git`,
/// then delegates verification to [`GitDirs`]. Returns `Some(main_repo_root)`
/// (via [`GitDirs::repository`], supporting both standard and bare
/// repositories) only when:
/// 1. The nearest `.git` entry is a regular file (never a symlink) containing a
///    valid `gitdir: <path>` pointing to `<common>/worktrees/<name>`.
/// 2. `<common>` is a valid git directory (`HEAD` file, `objects` directory, and
///    no `commondir` file) referenced by `<admin>/commondir`.
/// 3. `<common>/worktrees/<name>/gitdir` is a regular file pointing back
///    to `<worktree_root>/.git` (bidirectional verification prevents a forged
///    `.git` file from spoofing a trusted main repository).
///
/// Returns `None` for normal repositories, submodules, non-git directories,
/// malformed files, or failed back-pointer checks. Never panics.
#[must_use]
pub fn resolve_worktree_main_root(dir: &Path) -> Option<PathBuf> {
    let canon_dir = fs::canonicalize(dir).ok()?;
    if !canon_dir.is_dir() {
        return None;
    }

    let wt_root = find_nearest_worktree_root(&canon_dir)?;
    let git = GitDirs::find_linked_worktree(&wt_root)?;
    Some(git.repository().to_path_buf())
}

/// Finds the nearest ancestor of `canon_dir` containing a regular `.git` file.
///
/// Stops immediately if the nearest `.git` entry is a directory (normal repo)
/// or a symlink (refused for security).
fn find_nearest_worktree_root(canon_dir: &Path) -> Option<PathBuf> {
    for ancestor in canon_dir.ancestors().take(MAX_ANCESTOR_DEPTH) {
        let dot_git = ancestor.join(GIT_DIR);
        match fs::symlink_metadata(&dot_git) {
            Ok(meta) if meta.file_type().is_file() => return Some(ancestor.to_path_buf()),
            Ok(_) => return None,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::MAX_UNTRUSTED_BYTES;
    use tempfile::tempdir;

    fn make_fake_common_worktree(
        common_git: &Path,
        wt_dir: &Path,
        name: &str,
        write_back_ptr: bool,
    ) {
        fs::create_dir_all(common_git.join("objects")).unwrap();
        fs::write(common_git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let wt_meta = common_git.join("worktrees").join(name);
        fs::create_dir_all(&wt_meta).unwrap();
        fs::create_dir_all(wt_dir).unwrap();
        fs::write(wt_meta.join("commondir"), "../..\n").unwrap();
        fs::write(
            wt_dir.join(".git"),
            format!("gitdir: {}\n", wt_meta.display()),
        )
        .unwrap();
        if write_back_ptr {
            let back = wt_dir.join(".git");
            fs::write(wt_meta.join("gitdir"), format!("{}\n", back.display())).unwrap();
        }
    }

    fn make_fake_worktree(main_repo: &Path, wt_dir: &Path, name: &str, write_back_ptr: bool) {
        make_fake_common_worktree(&main_repo.join(".git"), wt_dir, name, write_back_ptr);
    }

    #[test]
    fn resolve_worktree_absolute_nested_and_relative() {
        let tmp = tempdir().unwrap();
        let main_repo = tmp.path().join("main");
        let wt = tmp.path().join("wt-1");
        let nested = wt.join("crates/app");
        make_fake_worktree(&main_repo, &wt, "wt-1", true);
        fs::create_dir_all(&nested).unwrap();

        let expected = fs::canonicalize(&main_repo).unwrap();
        assert_eq!(resolve_worktree_main_root(&wt), Some(expected.clone()));
        assert_eq!(resolve_worktree_main_root(&nested), Some(expected.clone()));

        let wt_rel = tmp.path().join("wt-rel");
        let wt_meta = main_repo.join(".git/worktrees/wt-rel");
        fs::create_dir_all(&wt_meta).unwrap();
        fs::create_dir_all(&wt_rel).unwrap();
        fs::write(
            wt_rel.join(".git"),
            "gitdir: ../main/.git/worktrees/wt-rel\n",
        )
        .unwrap();
        fs::write(wt_meta.join("commondir"), "../..\n").unwrap();
        fs::write(wt_meta.join("gitdir"), "../../../../wt-rel/.git\n").unwrap();
        assert_eq!(resolve_worktree_main_root(&wt_rel), Some(expected));
    }

    #[test]
    fn resolve_worktree_supports_bare_repository_and_requires_git_layout() {
        let tmp = tempdir().unwrap();
        let bare_repo = tmp.path().join("repo.git");
        let wt = tmp.path().join("wt-bare");
        let nested = wt.join("src");
        make_fake_common_worktree(&bare_repo, &wt, "wt-bare", true);
        fs::create_dir_all(&nested).unwrap();

        let expected = fs::canonicalize(&bare_repo).unwrap();
        assert_eq!(resolve_worktree_main_root(&wt), Some(expected.clone()));
        assert_eq!(resolve_worktree_main_root(&nested), Some(expected.clone()));

        let data = tmp.path().join("plugin-data");
        fs::create_dir_all(&data).unwrap();
        let canon_data = fs::canonicalize(&data).unwrap();
        assert_eq!(
            validate_tab_root(&wt, &expected, &canon_data, true).unwrap(),
            fs::canonicalize(&wt).unwrap()
        );

        // Missing HEAD or objects on common directory is rejected.
        let no_head = tmp.path().join("no-head.git");
        let wt_no_head = tmp.path().join("wt-no-head");
        make_fake_common_worktree(&no_head, &wt_no_head, "wt-no-head", true);
        fs::remove_file(no_head.join("HEAD")).unwrap();
        assert_eq!(resolve_worktree_main_root(&wt_no_head), None);

        let no_objects = tmp.path().join("no-objects.git");
        let wt_no_objects = tmp.path().join("wt-no-objects");
        make_fake_common_worktree(&no_objects, &wt_no_objects, "wt-no-objects", true);
        fs::remove_dir(no_objects.join("objects")).unwrap();
        assert_eq!(resolve_worktree_main_root(&wt_no_objects), None);
    }

    #[test]
    fn spoofed_missing_backptr_normal_repo_and_submodule_rejected() {
        let tmp = tempdir().unwrap();
        let main_repo = tmp.path().join("main");
        let real_wt = tmp.path().join("real-wt");
        let fake_wt = tmp.path().join("evil-wt");
        let no_back = tmp.path().join("no-back");
        make_fake_worktree(&main_repo, &real_wt, "real-wt", true);
        make_fake_worktree(&main_repo, &no_back, "no-back", false);
        fs::create_dir_all(&fake_wt).unwrap();
        fs::copy(real_wt.join(".git"), fake_wt.join(".git")).unwrap();

        assert_eq!(resolve_worktree_main_root(&fake_wt), None);
        assert_eq!(resolve_worktree_main_root(&no_back), None);
        assert_eq!(resolve_worktree_main_root(&main_repo), None);

        // Submodule under `.git/modules/<name>` is not a worktree.
        let sub = tmp.path().join("sub");
        let modules = main_repo.join(".git/modules/sub");
        fs::create_dir_all(&modules).unwrap();
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join(".git"), format!("gitdir: {}\n", modules.display())).unwrap();
        fs::write(
            modules.join("gitdir"),
            format!("{}\n", sub.join(".git").display()),
        )
        .unwrap();
        assert_eq!(resolve_worktree_main_root(&sub), None);

        #[cfg(unix)]
        {
            let sym = tmp.path().join("sym-evil");
            fs::create_dir_all(&sym).unwrap();
            std::os::unix::fs::symlink(real_wt.join(".git"), sym.join(".git")).unwrap();
            assert_eq!(resolve_worktree_main_root(&sym), None);
        }
    }

    #[test]
    fn malformed_and_oversized_gitfiles_never_panic() {
        let tmp = tempdir().unwrap();
        for (name, bytes) in [
            ("empty", b"".as_slice()),
            ("no_prefix", b"/some/path\n"),
            ("empty_target", b"gitdir:   \n"),
            ("nul_byte", b"gitdir: /a\0b\n"),
            ("bad_utf8", &[0xff, 0xfe, 0xfd]),
            ("multiline", b"gitdir: /a\nextra\n"),
        ] {
            let dir = tmp.path().join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(".git"), bytes).unwrap();
            assert_eq!(resolve_worktree_main_root(&dir), None, "case {name}");
        }

        let big = tmp.path().join("oversized");
        fs::create_dir_all(&big).unwrap();
        let len = usize::try_from(MAX_UNTRUSTED_BYTES).unwrap() + 1;
        let payload = format!("gitdir: {}\n", "a".repeat(len));
        fs::write(big.join(".git"), payload).unwrap();
        assert_eq!(resolve_worktree_main_root(&big), None);
    }

    #[test]
    fn validate_tab_root_enforces_boundaries() {
        let tmp = tempdir().unwrap();
        let (p, data) = (tmp.path().join("project"), tmp.path().join("plugin-data"));
        let (nested, data_sub) = (p.join("sub"), data.join("workspace"));
        let (outside, sibling) = (tmp.path().join("outside"), tmp.path().join("project-evil"));
        let (wt, other_wt) = (tmp.path().join("wt/wt-1"), tmp.path().join("wt/other-wt"));
        for dir in [&nested, &data_sub, &outside, &sibling] {
            fs::create_dir_all(dir).unwrap();
        }
        make_fake_worktree(&p, &wt, "wt-1", true);
        make_fake_worktree(&tmp.path().join("other-repo"), &other_wt, "other-wt", true);

        let ok = |cand: &Path, allow_wt: bool| validate_tab_root(cand, &p, &data, allow_wt);
        let canon = |path: &Path| fs::canonicalize(path).unwrap();
        assert_eq!(ok(&nested, false).unwrap(), canon(&nested));
        assert_eq!(ok(Path::new("sub"), false).unwrap(), canon(&nested));
        assert_eq!(ok(&data_sub, false).unwrap(), canon(&data_sub));
        assert_eq!(ok(&wt, true).unwrap(), canon(&wt));

        for (cand, allow_wt) in [
            (&wt, false),
            (&other_wt, true),
            (&outside, true),
            (&sibling, true),
            (&tmp.path().join("missing"), true),
        ] {
            assert!(matches!(
                ok(cand, allow_wt),
                Err(TabRootError::PermissionDenied(_))
            ));
        }

        let file = p.join("file.rs");
        fs::write(&file, "fn main() {}\n").unwrap();
        for bad in [Path::new(""), &p.join("missing"), &file] {
            assert!(matches!(ok(bad, true), Err(TabRootError::NotADirectory(_))));
        }
    }

    #[test]
    fn tab_context_map_operations() {
        let ctx = |root: &str, title: Option<&str>, owner: &str| TabContext {
            root: PathBuf::from(root),
            title: title.map(str::to_owned),
            owner_plugin: Some(owner.to_owned()),
        };
        let mut map = TabContextMap::new();
        let default = Path::new("/default");
        assert_eq!(map.effective_root(TabId(1), default), default);
        map.insert(TabId(2), ctx("/wt/a", Some("Agent A"), "agent"));
        map.insert(TabId(3), ctx("/wt/a", None, "other"));
        assert_eq!(map.effective_root(TabId(2), default), Path::new("/wt/a"));
        assert_eq!(map.title(TabId(2)), Some("Agent A"));
        assert_eq!(map.remove_by_owner("agent"), vec![TabId(2)]);
        assert!(!map.contains(TabId(2)) && map.contains(TabId(3)));
    }
}
