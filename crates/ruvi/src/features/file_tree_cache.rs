//! In-memory directory entry cache and filtering for [`FileTree`].

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::{FileTree, FileTreeEntry};

/// Cached filesystem metadata for a single child entry in a scanned directory.
pub(super) struct CachedDirEntry {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) name_lower: String,
    pub(super) is_dir: bool,
    pub(super) canonical_path: Option<PathBuf>,
}

/// Scans `dir` on disk, resolving symlink directory status, precomputing lowercase
/// sort/filter keys, caching canonical paths for directories, and sorting once.
pub(super) fn scan_dir(dir: &Path, show_hidden: bool) -> Vec<CachedDirEntry> {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut items = Vec::new();
    for entry_res in read_dir {
        let Ok(entry) = entry_res else {
            continue;
        };
        let os_name = entry.file_name();
        let name = os_name.to_string_lossy().into_owned();
        if name == "." || name == ".." {
            continue;
        }
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let is_dir = match entry.file_type() {
            Ok(ft) if ft.is_dir() => true,
            Ok(ft) if ft.is_symlink() => fs::metadata(&path).is_ok_and(|m| m.is_dir()),
            _ => false,
        };
        let name_lower = name.to_lowercase();
        let canonical_path = if is_dir {
            fs::canonicalize(&path).ok()
        } else {
            None
        };
        items.push(CachedDirEntry {
            path,
            name,
            name_lower,
            is_dir,
            canonical_path,
        });
    }

    items.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name_lower.cmp(&b.name_lower))
            .then_with(|| a.name.cmp(&b.name))
    });
    items
}

impl FileTree {
    /// Clears cached directory listings and rescans the root and all expanded directories.
    pub(super) fn refresh_from_disk(&mut self) {
        self.dir_cache.clear();
        self.root_canonical = fs::canonicalize(&self.root).ok();
        self.watch_dirty = true;
        self.rebuild_visible_entries();
    }

    /// Rebuilds the visible entry list from `dir_cache`, lazily scanning only missing
    /// reachable directories. When the root and all expanded directories are already
    /// cached, this performs zero filesystem calls.
    pub(super) fn rebuild_visible_entries(&mut self) {
        let prev_selected = self.entries.get(self.selected).map(|e| e.path.clone());
        self.ensure_tree_cached();

        let mut rebuilt = Vec::new();
        let mut visited = BTreeSet::new();
        if let Some(ref canon) = self.root_canonical {
            visited.insert(canon.clone());
        }

        let query_lower = self.filter_query.to_lowercase();
        self.collect_cached_entries(&self.root, 0, &query_lower, &mut visited, &mut rebuilt);
        self.entries = rebuilt;

        if let Some(prev) = prev_selected
            && let Some(idx) = self.entries.iter().position(|e| e.path == prev)
        {
            self.selected = idx;
        } else if self.selected >= self.entries.len() {
            self.selected = self.entries.len().saturating_sub(1);
        }
    }

    /// Evicts `dir` and any cached descendant directories so a later expand rescans fresh.
    pub(super) fn evict_cached_subtree(&mut self, dir: &Path) -> bool {
        let before = self.dir_cache.len();
        self.dir_cache.retain(|cached, _| !cached.starts_with(dir));
        let evicted = self.dir_cache.len() != before;
        if evicted {
            self.watch_dirty = true;
        }
        evicted
    }

    /// Returns the currently visible cached directories to watch if the watched set
    /// changed since the last sync, or `None` when unchanged (O(1) during filtering).
    #[must_use]
    pub fn take_watched_dirs_if_changed(&mut self) -> Option<Vec<PathBuf>> {
        if !self.watch_dirty {
            return None;
        }
        self.watch_dirty = false;
        if !self.open {
            return Some(Vec::new());
        }
        Some(self.dir_cache.keys().cloned().collect())
    }

    /// Invalidates a single cached directory whose entries changed on disk (e.g. from a
    /// non-recursive directory watch event), preserving untouched sibling cached directories.
    ///
    /// If the tree is open and an affected cached directory was dropped, refreshes the
    /// visible entries and returns `true` so the caller can redraw.
    pub fn invalidate_dir(&mut self, dir: &Path) -> bool {
        if (self.root.starts_with(dir) && self.root != dir)
            || self
                .root_canonical
                .as_ref()
                .is_some_and(|canon| canon.starts_with(dir) && canon != dir)
        {
            return self.invalidate_all();
        }

        let mut evicted = self.dir_cache.remove(dir).is_some();
        if self.root_canonical.as_deref() == Some(dir) {
            evicted |= self.dir_cache.remove(&self.root).is_some();
        } else if let Some(canon_root) = self.root_canonical.clone()
            && let Ok(rel) = dir.strip_prefix(&canon_root)
        {
            let mapped = self.root.join(rel);
            evicted |= self.dir_cache.remove(&mapped).is_some();
        }

        let symlink_matches: Vec<PathBuf> = self
            .dir_cache
            .values()
            .flat_map(|items| items.iter())
            .filter(|item| item.is_dir && item.canonical_path.as_deref() == Some(dir))
            .map(|item| item.path.clone())
            .collect();
        for sym_path in symlink_matches {
            evicted |= self.dir_cache.remove(&sym_path).is_some();
        }

        if evicted {
            self.watch_dirty = true;
            if self.open {
                self.rebuild_visible_entries();
                return true;
            }
        }
        false
    }

    /// Invalidates cached directory listings affected by a filesystem change at `path`.
    ///
    /// If the tree is open and an affected cached directory was dropped, refreshes the
    /// visible entries and returns `true` so the caller can redraw.
    pub fn invalidate_path(&mut self, path: &Path) -> bool {
        if self.root.starts_with(path)
            || self
                .root_canonical
                .as_ref()
                .is_some_and(|canon| canon.starts_with(path))
        {
            return self.invalidate_all();
        }

        let mut evicted = self.evict_path_and_parent(path);
        if let Some(canon_root) = self.root_canonical.clone()
            && let Ok(rel) = path.strip_prefix(&canon_root)
        {
            let mapped = self.root.join(rel);
            evicted |= self.evict_path_and_parent(&mapped);
        }

        if evicted && self.open {
            self.rebuild_visible_entries();
            return true;
        }
        false
    }

    /// Clears all cached directory listings. If the tree is open, rescans from disk and
    /// returns `true` so the caller can redraw.
    pub fn invalidate_all(&mut self) -> bool {
        self.dir_cache.clear();
        self.root_canonical = None;
        self.watch_dirty = true;
        if self.open {
            self.refresh_from_disk();
            return true;
        }
        false
    }

    /// Number of `scan_dir` disk scans performed by this tree (test instrumentation).
    #[cfg(test)]
    #[must_use]
    pub const fn dir_scan_count(&self) -> usize {
        self.scan_dir_count
    }

    /// Resets the test `scan_dir` call counter to zero.
    #[cfg(test)]
    pub fn reset_dir_scan_count(&mut self) {
        self.scan_dir_count = 0;
    }

    fn evict_path_and_parent(&mut self, path: &Path) -> bool {
        let mut evicted = self.evict_cached_subtree(path);
        if let Some(parent) = path.parent() {
            evicted |= self.dir_cache.remove(parent).is_some();
        }
        evicted
    }

    fn scan_dir_into_cache(&mut self, dir: &Path) {
        let entries = scan_dir(dir, self.show_hidden);
        #[cfg(test)]
        {
            self.scan_dir_count += 1;
        }
        if self.dir_cache.insert(dir.to_path_buf(), entries).is_none() {
            self.watch_dirty = true;
        }
    }

    fn ensure_tree_cached(&mut self) {
        let root_missing = !self.dir_cache.contains_key(&self.root);
        if root_missing {
            let root = self.root.clone();
            if self.root_canonical.is_none() {
                self.root_canonical = fs::canonicalize(&root).ok();
            }
            self.scan_dir_into_cache(&root);
        }

        if !root_missing
            && self
                .expanded_dirs
                .iter()
                .all(|d| self.dir_cache.contains_key(d))
        {
            return;
        }

        let mut visited = BTreeSet::new();
        if let Some(ref canon) = self.root_canonical {
            visited.insert(canon.clone());
        }
        let root = self.root.clone();
        let mut reachable = BTreeSet::new();
        reachable.insert(root.clone());
        self.ensure_dir_tree_cached(&root, &mut visited, &mut reachable);
        let before = self.dir_cache.len();
        self.dir_cache
            .retain(|cached, _| reachable.contains(cached));
        if self.dir_cache.len() != before {
            self.watch_dirty = true;
        }
    }

    fn ensure_dir_tree_cached(
        &mut self,
        dir: &Path,
        visited: &mut BTreeSet<PathBuf>,
        reachable: &mut BTreeSet<PathBuf>,
    ) {
        let expanded_children: Vec<(PathBuf, Option<PathBuf>)> = self
            .dir_cache
            .get(dir)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| item.is_dir && self.expanded_dirs.contains(&item.path))
                    .map(|item| (item.path.clone(), item.canonical_path.clone()))
                    .collect()
            })
            .unwrap_or_default();

        for (child_path, canon_opt) in expanded_children {
            let can_descend = canon_opt.as_ref().is_none_or(|c| visited.insert(c.clone()));
            if can_descend {
                reachable.insert(child_path.clone());
                if !self.dir_cache.contains_key(&child_path) {
                    self.scan_dir_into_cache(&child_path);
                }
                self.ensure_dir_tree_cached(&child_path, visited, reachable);
                if let Some(c) = canon_opt {
                    visited.remove(&c);
                }
            }
        }
    }

    fn collect_cached_entries(
        &self,
        dir: &Path,
        depth: usize,
        query_lower: &str,
        visited: &mut BTreeSet<PathBuf>,
        out: &mut Vec<FileTreeEntry>,
    ) -> bool {
        let Some(items) = self.dir_cache.get(dir) else {
            return false;
        };

        let mut any_match = false;
        for item in items {
            let expanded = item.is_dir && self.expanded_dirs.contains(&item.path);
            let direct_match = query_lower.is_empty() || item.name_lower.contains(query_lower);

            let mut children = Vec::new();
            let mut child_matched = false;
            if expanded {
                let can_descend = item
                    .canonical_path
                    .as_ref()
                    .is_none_or(|c| visited.insert(c.clone()));
                if can_descend {
                    child_matched = self.collect_cached_entries(
                        &item.path,
                        depth + 1,
                        query_lower,
                        visited,
                        &mut children,
                    );
                    if let Some(ref c) = item.canonical_path {
                        visited.remove(c);
                    }
                }
            }

            if query_lower.is_empty() || direct_match || child_matched {
                any_match = true;
                out.push(FileTreeEntry {
                    path: item.path.clone(),
                    name: item.name.clone(),
                    is_dir: item.is_dir,
                    depth,
                    expanded,
                    direct_match,
                });
                out.extend(children);
            }
        }
        any_match
    }
}
