//! Ignore-safe filesystem watcher and deterministic debounce queue (`T2.5`).

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use notify::EventKind;
use notify::event::{ModifyKind, RenameMode};
use thiserror::Error;

/// Default debounce window for coalescing filesystem notifications (`250 ms`).
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(250);

/// Default self-save suppression window (`750 ms`, strictly greater than [`DEFAULT_DEBOUNCE`]).
pub const DEFAULT_SELF_SAVE_SUPPRESS: Duration = Duration::from_millis(750);

/// Errors returned by [`FileWatcher`] operations.
#[derive(Debug, Error)]
pub enum WatcherError {
    /// Underlying `notify` watcher error.
    #[error("filesystem watcher error: {0}")]
    Notify(#[from] notify::Error),
    /// Underlying I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    /// Target file path has no parent directory to watch.
    #[error("path has no parent directory: {}", .0.display())]
    MissingParent(PathBuf),
}

/// Logical category of a watched filesystem event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WatchCategory {
    /// An explicitly registered open buffer file.
    BufferFile,
    /// Git state file (`HEAD` or `index`).
    GitState,
    /// Theme TOML file (`*.toml`) inside the themes directory.
    ThemeFile,
    /// The user's `config.toml`.
    ConfigFile,
}

/// Debounced, normalized filesystem event emitted by [`FileWatcher`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchEvent {
    /// An open buffer file was created or modified on disk.
    BufferFileChanged(PathBuf),
    /// An open buffer file was removed or renamed away on disk.
    BufferFileRemoved(PathBuf),
    /// A watched Git state file (`HEAD` or `index`) changed.
    GitStateChanged(PathBuf),
    /// A theme `*.toml` file changed.
    ThemeChanged(PathBuf),
    /// The watched `config.toml` was created, modified or replaced.
    ConfigChanged(PathBuf),
}

mod debounce;
mod dirs;
mod path;
mod policy;

pub use debounce::DebounceQueue;
use dirs::DirWatches;
pub use path::normalize_watch_path;
pub use policy::{FileChangeDecision, evaluate_external_change};

/// Ignore-safe, non-recursive filesystem watcher with reference-counted directory
/// watches, deterministic debouncing, and self-save suppression.
pub struct FileWatcher {
    dirs: DirWatches,
    raw_rx: Receiver<notify::Result<notify::Event>>,
    debounce: DebounceQueue,
    watched_files: BTreeMap<PathBuf, PathBuf>,
    watched_git_dirs: BTreeSet<PathBuf>,
    watched_themes_dirs: BTreeSet<PathBuf>,
    watched_config_files: BTreeSet<PathBuf>,
    suppressed_saves: BTreeMap<PathBuf, Instant>,
}

impl std::fmt::Debug for FileWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileWatcher")
            .field("watched_dirs", &self.dirs.paths().collect::<Vec<_>>())
            .field("watched_files_count", &self.watched_files.len())
            .field("watched_git_dirs", &self.watched_git_dirs)
            .field("watched_themes_dirs", &self.watched_themes_dirs)
            .field("debounce_len", &self.debounce.len())
            .finish_non_exhaustive()
    }
}

impl FileWatcher {
    /// Creates a new [`FileWatcher`] using `notify::recommended_watcher`.
    ///
    /// When `on_raw_event` is provided, it is invoked from the watcher callback
    /// thread so UI event loops can wake up immediately without polling.
    pub fn new(
        debounce: Duration,
        on_raw_event: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, WatcherError> {
        let (tx, raw_rx) = mpsc::channel();
        let watcher = notify::recommended_watcher(move |res| {
            let _ = tx.send(res);
            if let Some(cb) = &on_raw_event {
                cb();
            }
        })?;

        Ok(Self {
            dirs: DirWatches::new(watcher),
            raw_rx,
            debounce: DebounceQueue::new(debounce),
            watched_files: BTreeMap::new(),
            watched_git_dirs: BTreeSet::new(),
            watched_themes_dirs: BTreeSet::new(),
            watched_config_files: BTreeSet::new(),
            suppressed_saves: BTreeMap::new(),
        })
    }

    /// Registers an open buffer file for ignore-safe parent-directory watching.
    ///
    /// Watches the file's parent directory with [`RecursiveMode::NonRecursive`](notify::RecursiveMode)
    /// using reference counting so multiple open files in the same directory share
    /// a single OS watch. A parent that is not there, or is removed or moved away
    /// later, is watched once it is there again.
    pub fn watch_buffer_file(&mut self, path: &Path) -> Result<(), WatcherError> {
        let norm = normalize_watch_path(path);
        if self.watched_files.contains_key(&norm) {
            return Ok(());
        }

        let parent = norm
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| WatcherError::MissingParent(norm.clone()))?
            .to_path_buf();

        self.dirs.acquire(&parent)?;
        self.watched_files.insert(norm, parent);
        Ok(())
    }

    /// Unregisters an open buffer file and decrements its parent directory watch refcount.
    pub fn unwatch_buffer_file(&mut self, path: &Path) -> Result<(), WatcherError> {
        let norm = normalize_watch_path(path);
        if let Some(parent) = self.watched_files.remove(&norm) {
            self.dirs.release(&parent)?;
        }
        Ok(())
    }

    /// Watches a Git directory (`NonRecursive`), filtering strictly to `HEAD` and `index`.
    ///
    /// Returns `Ok(())` as a clean no-op if `git_dir` does not exist.
    pub fn watch_git_dir(&mut self, git_dir: &Path) -> Result<(), WatcherError> {
        if !git_dir.is_dir() {
            return Ok(());
        }
        let norm = normalize_watch_path(git_dir);
        if self.watched_git_dirs.contains(&norm) {
            return Ok(());
        }
        self.dirs.acquire(&norm)?;
        self.watched_git_dirs.insert(norm);
        Ok(())
    }

    /// Watches a themes directory (`NonRecursive`), filtering strictly to `*.toml` files.
    ///
    /// Returns `Ok(())` as a clean no-op if `themes_dir` does not exist yet.
    pub fn watch_themes_dir(&mut self, themes_dir: &Path) -> Result<(), WatcherError> {
        if !themes_dir.is_dir() {
            return Ok(());
        }
        let norm = normalize_watch_path(themes_dir);
        if self.watched_themes_dirs.contains(&norm) {
            return Ok(());
        }
        self.dirs.acquire(&norm)?;
        self.watched_themes_dirs.insert(norm);
        Ok(())
    }

    /// Watches the user's `config.toml` through its parent directory (editors save by
    /// replacing the file, so the file itself cannot be watched), reporting only that file.
    ///
    /// Returns `Ok(())` as a clean no-op if the parent directory does not exist yet.
    pub fn watch_config_file(&mut self, config_file: &Path) -> Result<(), WatcherError> {
        let norm = normalize_watch_path(config_file);
        let parent = norm.parent().filter(|p| p.is_dir()).map(Path::to_path_buf);
        let Some(parent) = parent else {
            return Ok(());
        };
        if self.watched_config_files.contains(&norm) {
            return Ok(());
        }
        self.dirs.acquire(&parent)?;
        self.watched_config_files.insert(norm);
        Ok(())
    }

    /// Suppresses external change events for `path` for `duration` (used after Ruvi's own saves).
    pub fn suppress_self_save(&mut self, path: &Path, duration: Duration) {
        self.suppress_self_save_at(path, Instant::now(), duration);
    }

    /// Suppresses external change events for `path` starting from an explicit `now` timestamp.
    pub fn suppress_self_save_at(&mut self, path: &Path, now: Instant, duration: Duration) {
        let norm = normalize_watch_path(path);
        self.suppressed_saves.insert(norm, now + duration);
    }

    /// Returns `true` if `path` is currently within an active self-save suppression window at `now`.
    #[must_use]
    pub fn is_suppressed(&self, path: &Path, now: Instant) -> bool {
        let norm = normalize_watch_path(path);
        self.is_suppressed_norm(&norm, now)
    }

    fn is_suppressed_norm(&self, norm_path: &Path, now: Instant) -> bool {
        self.suppressed_saves
            .get(norm_path)
            .is_some_and(|&until| now < until)
    }

    /// Returns the number of OS directory watches currently active (useful for diagnostics/tests).
    #[must_use]
    pub fn active_dir_watch_count(&self) -> usize {
        self.dirs.len()
    }

    /// Returns the next debounce deadline, or `None` when no events are queued.
    #[must_use]
    pub fn next_debounce_deadline(&self) -> Option<Instant> {
        self.debounce.next_deadline()
    }

    /// Drains pending raw `notify` events, coalesces them through the debounce queue,
    /// and returns all ready [`WatchEvent`]s at `now` (filtering out suppressed self-saves).
    pub fn poll_events(&mut self, now: Instant) -> Vec<WatchEvent> {
        self.suppressed_saves.retain(|_, &mut until| now < until);

        while let Ok(res) = self.raw_rx.try_recv() {
            let Ok(event) = res else {
                continue;
            };
            self.ingest_raw_event(&event, now);
        }

        self.debounce
            .drain_ready(now)
            .into_iter()
            .filter(|ev| match ev {
                WatchEvent::BufferFileChanged(path) => !self.is_suppressed_norm(path, now),
                _ => true,
            })
            .collect()
    }

    /// The name `path` of an event has here. A watched file keeps its own,
    /// also when it is now a link to another file.
    fn event_path(&self, path: &Path) -> PathBuf {
        if self.watched_files.contains_key(path) {
            path.to_path_buf()
        } else {
            normalize_watch_path(path)
        }
    }

    fn ingest_raw_event(&mut self, event: &notify::Event, now: Instant) {
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }

        self.follow_dirs(event, now);

        match event.kind {
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if event.paths.len() >= 2 => {
                let from_norm = self.event_path(&event.paths[0]);
                if !from_norm.exists() {
                    self.classify_and_push(from_norm, true, now);
                }
                let to_norm = self.event_path(&event.paths[1]);
                self.classify_and_push(to_norm, false, now);
            }
            EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
                for path in &event.paths {
                    let norm = self.event_path(path);
                    let removed = !norm.exists();
                    self.classify_and_push(norm, removed, now);
                }
            }
            EventKind::Remove(_) => {
                for path in &event.paths {
                    let norm = self.event_path(path);
                    let removed = !norm.exists();
                    self.classify_and_push(norm, removed, now);
                }
            }
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any | EventKind::Other => {
                for path in &event.paths {
                    let norm = self.event_path(path);
                    let removed = !norm.exists();
                    self.classify_and_push(norm, removed, now);
                }
            }
            EventKind::Access(_) => {}
        }
    }

    /// Keeps watching directories by name when one is removed, moved or made.
    fn follow_dirs(&mut self, event: &notify::Event, now: Instant) {
        let came = match event.kind {
            // The `From` and `To` events that come first already say it all.
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => return,
            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => false,
            EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => true,
            _ => return,
        };
        for path in &event.paths {
            let dirs = match came {
                false => self.dirs.gone(path),
                true if path.is_dir() => self.dirs.appeared(path),
                true => continue,
            };
            for dir in dirs {
                self.report_dir(&dir, now);
            }
        }
    }

    /// Reports the watched files of a directory that was lost or is back, since
    /// nothing told what happened to them in between.
    fn report_dir(&mut self, dir: &Path, now: Instant) {
        let back = self.dirs.is_watched(dir);
        let mut paths: Vec<PathBuf> = self
            .watched_files
            .keys()
            .chain(&self.watched_config_files)
            .filter(|path| path.parent() == Some(dir))
            .cloned()
            .collect();
        if self.watched_git_dirs.contains(dir) {
            paths.extend([dir.join("HEAD"), dir.join("index")]);
        }
        if back && self.watched_themes_dirs.contains(dir) {
            let themes = std::fs::read_dir(dir).into_iter().flatten().flatten();
            paths.extend(themes.map(|entry| entry.path()));
        }
        for path in paths {
            let removed = !path.exists();
            // A file of a directory that is back and is not there was reported before.
            if !(back && removed) {
                self.classify_and_push(path, removed, now);
            }
        }
    }

    fn classify_and_push(&mut self, norm: PathBuf, removed: bool, now: Instant) {
        if self.watched_config_files.contains(&norm) {
            // Not a `return`: the file may also be an open buffer.
            self.debounce
                .push(WatchCategory::ConfigFile, norm.clone(), removed, now);
        }
        if self.watched_files.contains_key(&norm) {
            if !removed && self.is_suppressed_norm(&norm, now) {
                return;
            }
            self.debounce
                .push(WatchCategory::BufferFile, norm, removed, now);
            return;
        }

        if let Some(parent) = norm.parent() {
            if self.watched_git_dirs.contains(parent)
                && norm
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == "HEAD" || name == "index")
            {
                self.debounce
                    .push(WatchCategory::GitState, norm, removed, now);
                return;
            }

            if self.watched_themes_dirs.contains(parent)
                && norm
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
            {
                self.debounce
                    .push(WatchCategory::ThemeFile, norm, removed, now);
            }
        }
    }
}
