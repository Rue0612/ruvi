//! What the filter finds in folders that are closed: the project's files,
//! listed away from the typing thread, put in the tree's order.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use super::{FileTree, FileTreeEntry, Wake};

/// Lists a project's files, relative to its root, without what is ignored.
/// The flag asks for dotfiles too.
pub type Lister = Arc<dyn Fn(&Path, bool) -> Vec<String> + Send + Sync>;

/// Most matches shown. A shorter query than what narrows to this is of no use.
pub(super) const MOST_FOUND: usize = 500;

/// Which files a list holds: the folder and whether dotfiles are in it.
type Listed = (PathBuf, bool);

#[derive(Default)]
pub(super) struct Search {
    /// `None` until the host gives one: then only open folders are searched.
    host: Option<(Lister, Wake)>,
    files: Option<(Listed, Vec<String>)>,
    /// The list being made, and of what.
    pending: Option<(Listed, Receiver<Vec<String>>)>,
}

/// One step of a path in the tree's order: folders first, then by name.
type Step = (bool, String, String);

impl Search {
    pub(super) fn set_host(&mut self, lister: Lister, wake: Wake) {
        self.host = Some((lister, wake));
    }

    /// Lists `root` anew; the list there is stays in use meanwhile.
    pub(super) fn list(&mut self, root: &Path, hidden: bool) {
        let Some((lister, wake)) = self.host.clone() else {
            return;
        };
        let (sent, received) = mpsc::channel();
        let folder = root.to_path_buf();
        // Without a thread only the open folders are searched.
        let spawned = thread::Builder::new()
            .name("file-tree-find".to_owned())
            .spawn(move || {
                if sent.send(lister(&folder, hidden)).is_ok() {
                    wake();
                }
            });
        if spawned.is_ok() {
            self.pending = Some(((root.to_path_buf(), hidden), received));
        }
    }

    /// Lists `root` unless that is done or under way.
    pub(super) fn list_once(&mut self, root: &Path, hidden: bool) {
        let of = |listed: &Listed| listed.0 == root && listed.1 == hidden;
        let done = self.files.as_ref().is_some_and(|(listed, _)| of(listed));
        let under_way = self.pending.as_ref().is_some_and(|(listed, _)| of(listed));
        if !done && !under_way {
            self.list(root, hidden);
        }
    }

    /// Takes a finished list. `true` when there is a new one.
    pub(super) fn poll(&mut self) -> bool {
        let Some((listed, received)) = &self.pending else {
            return false;
        };
        let Ok(files) = received.try_recv() else {
            return false;
        };
        self.files = Some((listed.clone(), files));
        self.pending = None;
        true
    }

    pub(super) const fn is_listing(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn files(&self, root: &Path) -> Option<&[String]> {
        self.files
            .as_ref()
            .filter(|((folder, _), _)| folder == root)
            .map(|(_, files)| files.as_slice())
    }
}

fn step(name: &str, is_dir: bool) -> Step {
    (!is_dir, name.to_lowercase(), name.to_owned())
}

/// The steps of `path`, all folders but perhaps the last.
fn steps(path: &Path, is_dir: bool) -> Vec<Step> {
    let names: Vec<_> = path
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy()),
            _ => None,
        })
        .collect();
    let last = names.len().saturating_sub(1);
    names
        .iter()
        .enumerate()
        .map(|(at, name)| step(name, is_dir || at < last))
        .collect()
}

impl FileTree {
    /// Adds to the entries found in open folders what the list of files has,
    /// with the folders that lead to it.
    pub(super) fn add_found(&mut self, query: &str) {
        let Some(files) = self.search.files(&self.root) else {
            return;
        };
        let mut tree: BTreeMap<Vec<Step>, FileTreeEntry> = BTreeMap::new();
        for entry in self.entries.drain(..) {
            let relative = entry.path.strip_prefix(&self.root).unwrap_or(&entry.path);
            tree.insert(steps(relative, entry.is_dir), entry);
        }
        let mut found = tree.values().filter(|entry| entry.direct_match).count();
        // A folder whose own name matched, with its `/`: the list is sorted,
        // so the files in it come next.
        let mut shown: Option<&str> = None;
        for file in files {
            if found >= MOST_FOUND {
                break;
            }
            // Only a deeper name adds anything to a folder that is shown.
            let rest = shown.and_then(|folder| file.strip_prefix(folder));
            if !rest.unwrap_or(file).to_lowercase().contains(query) {
                continue;
            }
            let names: Vec<&str> = file.split('/').collect();
            let matches = |name: &&str| name.to_lowercase().contains(query);
            let Some(deepest) = names.iter().rposition(matches) else {
                continue;
            };
            // The list may be older than a removal.
            if self.root.join(file).symlink_metadata().is_err() {
                continue;
            }
            if deepest + 1 < names.len() {
                let bytes: usize = names[..=deepest].iter().map(|name| name.len() + 1).sum();
                shown = file.get(..bytes);
            }
            let mut key = Vec::new();
            let mut path = self.root.clone();
            for (depth, name) in names.iter().take(deepest + 1).enumerate() {
                let is_dir = depth + 1 < names.len();
                key.push(step(name, is_dir));
                path.push(name);
                tree.entry(key.clone()).or_insert_with(|| {
                    let direct_match = matches(name);
                    found += usize::from(direct_match);
                    FileTreeEntry {
                        path: path.clone(),
                        name: (*name).to_owned(),
                        is_dir,
                        depth,
                        expanded: false,
                        direct_match,
                    }
                });
            }
        }
        // A folder with entries under it is drawn open.
        let parents: std::collections::BTreeSet<PathBuf> = tree
            .values()
            .filter_map(|entry| entry.path.parent().map(Path::to_path_buf))
            .collect();
        self.entries = tree
            .into_values()
            .map(|mut entry| {
                entry.expanded |= entry.is_dir && parents.contains(&entry.path);
                entry
            })
            .collect();
    }

    /// Takes a finished list of files into the tree. `true` when the screen
    /// changed.
    pub fn poll(&mut self) -> bool {
        if !self.search.poll() || !self.open || self.filter_query.is_empty() {
            return false;
        }
        self.refresh();
        if !self
            .entries
            .get(self.selected)
            .is_some_and(|e| e.direct_match)
        {
            self.select_first_direct_match();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use ruvi_core::editor::FloatId;
    use ruvi_modal::{CommandId, KeyPress};

    use super::*;

    fn lister() -> Lister {
        Arc::new(|_, _| vec!["docs/images/map.png".to_owned(), "src/a.rs".to_owned()])
    }

    #[test]
    fn the_filter_finds_and_opens_closed_folders() {
        let dir = tempfile::tempdir().expect("a folder");
        std::fs::create_dir_all(dir.path().join("docs/images")).expect("folders");
        std::fs::create_dir(dir.path().join("src")).expect("a folder");
        std::fs::write(dir.path().join("docs/images/map.png"), "").expect("a file");
        std::fs::write(dir.path().join("src/a.rs"), "").expect("a file");
        let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
        tree.set_search(lister(), Arc::new(|| {}));
        tree.open(None);
        tree.handle_command(&CommandId::new("file_tree.filter"));
        for ch in "map".chars() {
            tree.handle_prompt_key(KeyPress::char(ch));
        }

        let end = Instant::now() + Duration::from_secs(10);
        while !tree.poll() {
            assert!(Instant::now() < end, "the list arrives");
            thread::sleep(Duration::from_millis(5));
        }

        let names: Vec<_> = tree.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["docs", "images", "map.png"]);
        assert_eq!(
            tree.selected_path(),
            Some(&*dir.path().join("docs/images/map.png"))
        );
    }

    #[test]
    fn a_matching_folder_is_shown_once_with_the_deeper_matches() {
        let dir = tempfile::tempdir().expect("a folder");
        std::fs::create_dir(dir.path().join("source")).expect("a folder");
        let names = ["source/a", "source/b", "source/c_source"];
        for name in names {
            std::fs::write(dir.path().join(name), "").expect("a file");
        }
        let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
        tree.search.files = Some((
            (dir.path().to_path_buf(), false),
            names.map(str::to_owned).to_vec(),
        ));
        tree.filter_query = "source".to_owned();

        tree.add_found("source");

        let shown: Vec<_> = tree.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(shown, ["source", "c_source"]);
    }
}
