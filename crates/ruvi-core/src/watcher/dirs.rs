//! The directory watches behind [`FileWatcher`](super::FileWatcher).
//!
//! The system's watch is on a directory, not on its name: it ends when the directory
//! is removed, and follows it when it is moved. So a directory that is not there
//! is waited for on its nearest parent that is, and watched again once it is back.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use notify::{ErrorKind, RecommendedWatcher, RecursiveMode, Watcher as _};

/// A directory somebody asked to watch.
struct Wanted {
    users: usize,
    /// What the system watches for it: the directory itself, or while it is missing
    /// its nearest parent. `None` when not even that could be watched.
    at: Option<PathBuf>,
}

/// Reference-counted, non-recursive directory watches.
pub(super) struct DirWatches {
    watcher: RecommendedWatcher,
    wanted: BTreeMap<PathBuf, Wanted>,
    /// System watches, with how many wanted directories rest on each.
    held: BTreeMap<PathBuf, usize>,
}

impl DirWatches {
    pub(super) fn new(watcher: RecommendedWatcher) -> Self {
        Self {
            watcher,
            wanted: BTreeMap::new(),
            held: BTreeMap::new(),
        }
    }

    /// Number of system watches.
    pub(super) fn len(&self) -> usize {
        self.held.len()
    }

    pub(super) fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.held.keys()
    }

    pub(super) fn acquire(&mut self, dir: &Path) -> notify::Result<()> {
        if let Some(wanted) = self.wanted.get_mut(dir) {
            wanted.users += 1;
            return Ok(());
        }
        let at = self.hold_nearest(dir)?;
        self.wanted
            .insert(dir.to_path_buf(), Wanted { users: 1, at });
        Ok(())
    }

    pub(super) fn release(&mut self, dir: &Path) -> notify::Result<()> {
        let Some(wanted) = self.wanted.get_mut(dir) else {
            return Ok(());
        };
        wanted.users -= 1;
        if wanted.users > 0 {
            return Ok(());
        }
        match self.wanted.remove(dir).and_then(|wanted| wanted.at) {
            Some(at) => self.let_go(&at),
            None => Ok(()),
        }
    }

    /// `path` was removed or moved away: the watches on it and below it are over.
    /// Returns the wanted directories that are now watched differently.
    pub(super) fn gone(&mut self, path: &Path) -> Vec<PathBuf> {
        let ended: Vec<PathBuf> = self
            .held
            .keys()
            .filter(|held| held.starts_with(path))
            .cloned()
            .collect();
        for held in &ended {
            self.held.remove(held);
            // `notify` has already forgotten a removed directory, but keeps the
            // watch on a moved one.
            let _ = self.watcher.unwatch(held);
        }
        let mut lost = Vec::new();
        for (dir, wanted) in &mut self.wanted {
            // Forgotten above, so there is nothing left to let go of.
            if wanted.at.take_if(|at| ended.contains(at)).is_some() {
                lost.push(dir.clone());
            }
        }
        self.place(&lost);
        lost
    }

    /// `path` appeared: directories waited for below a parent may be there now.
    /// Returns the ones that are back.
    pub(super) fn appeared(&mut self, path: &Path) -> Vec<PathBuf> {
        let waiting: Vec<PathBuf> = self
            .wanted
            .iter()
            .filter(|(dir, wanted)| {
                wanted.at.as_deref() != Some(dir.as_path()) && dir.starts_with(path)
            })
            .map(|(dir, _)| dir.clone())
            .collect();
        self.place(&waiting);
        let mut back = waiting;
        back.retain(|dir| self.is_watched(dir));
        back
    }

    /// Watches each of `dirs`, or the nearest parent of it that is there.
    fn place(&mut self, dirs: &[PathBuf]) {
        for dir in dirs {
            // The new watch first, so that a shared one is not dropped in between.
            let at = self.hold_nearest(dir).ok().flatten();
            let Some(wanted) = self.wanted.get_mut(dir) else {
                continue;
            };
            if let Some(old) = std::mem::replace(&mut wanted.at, at) {
                let _ = self.let_go(&old);
            }
        }
    }

    /// `true` when `dir` itself is watched, not a parent of it.
    pub(super) fn is_watched(&self, dir: &Path) -> bool {
        self.wanted
            .get(dir)
            .is_some_and(|wanted| wanted.at.as_deref() == Some(dir))
    }

    /// Watches `dir`, or its nearest parent that is a directory.
    fn hold_nearest(&mut self, dir: &Path) -> notify::Result<Option<PathBuf>> {
        loop {
            let Some(found) = nearest_dir(dir) else {
                return Ok(None);
            };
            self.hold(found)?;
            // A directory made before the watch was in place sends no event.
            if nearest_dir(dir) == Some(found) {
                return Ok(Some(found.to_path_buf()));
            }
            self.let_go(found)?;
        }
    }

    fn hold(&mut self, path: &Path) -> notify::Result<()> {
        if let Some(count) = self.held.get_mut(path) {
            *count += 1;
            return Ok(());
        }
        self.watcher.watch(path, RecursiveMode::NonRecursive)?;
        self.held.insert(path.to_path_buf(), 1);
        Ok(())
    }

    fn let_go(&mut self, path: &Path) -> notify::Result<()> {
        let Some(count) = self.held.get_mut(path) else {
            return Ok(());
        };
        *count -= 1;
        if *count > 0 {
            return Ok(());
        }
        self.held.remove(path);
        match self.watcher.unwatch(path) {
            Err(err) if !matches!(err.kind, ErrorKind::WatchNotFound) && !is_gone(&err) => Err(err),
            _ => Ok(()),
        }
    }
}

fn nearest_dir(dir: &Path) -> Option<&Path> {
    dir.ancestors().find(|path| path.is_dir())
}

fn is_gone(err: &notify::Error) -> bool {
    matches!(&err.kind, ErrorKind::Io(io) if io.kind() == io::ErrorKind::NotFound)
}
