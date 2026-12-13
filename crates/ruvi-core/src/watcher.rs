//! Ignore-safe filesystem watcher and deterministic debounce queue (`T2.5`).

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use notify::event::{ModifyKind, RenameMode};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingEntry {
    removed: bool,
    deadline: Instant,
}

/// Deterministic, non-polling debounce queue for filesystem watch events.
///
/// Repeated events for the same `(WatchCategory, PathBuf)` coalesce and refresh
/// the deadline to `now + debounce`. When empty, [`DebounceQueue::next_deadline`]
/// returns `None` so event loops can sleep with `0.0%` idle CPU.
#[derive(Clone, Debug)]
pub struct DebounceQueue {
    debounce: Duration,
    pending: BTreeMap<(WatchCategory, PathBuf), PendingEntry>,
}

impl DebounceQueue {
    /// Creates an empty [`DebounceQueue`] with the given `debounce` duration.
    #[must_use]
    pub fn new(debounce: Duration) -> Self {
        Self {
            debounce,
            pending: BTreeMap::new(),
        }
    }

    /// Returns the configured debounce duration.
    #[must_use]
    pub const fn debounce(&self) -> Duration {
        self.debounce
    }

    /// Returns `true` when no events are waiting in the queue.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Returns the number of distinct pending `(category, path)` entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Enqueues or coalesces an event for `(category, path)` at timestamp `now`.
    pub fn push(&mut self, category: WatchCategory, path: PathBuf, removed: bool, now: Instant) {
        let deadline = now + self.debounce;
        self.pending
            .insert((category, path), PendingEntry { removed, deadline });
    }

    /// Returns the earliest pending debounce deadline, or `None` when idle.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pending.values().map(|entry| entry.deadline).min()
    }

    /// Drains all events whose deadline is `<= now` in deterministic order.
    pub fn drain_ready(&mut self, now: Instant) -> Vec<WatchEvent> {
        let ready_keys: Vec<(WatchCategory, PathBuf)> = self
            .pending
            .iter()
            .filter(|(_, entry)| entry.deadline <= now)
            .map(|(key, _)| key.clone())
            .collect();

        let mut events = Vec::with_capacity(ready_keys.len());
        for key in ready_keys {
            if let Some(entry) = self.pending.remove(&key) {
                let (category, path) = key;
                let event = match category {
                    WatchCategory::BufferFile => {
                        if entry.removed {
                            WatchEvent::BufferFileRemoved(path)
                        } else {
                            WatchEvent::BufferFileChanged(path)
                        }
                    }
                    WatchCategory::GitState => WatchEvent::GitStateChanged(path),
                    WatchCategory::ThemeFile => WatchEvent::ThemeChanged(path),
                };
                events.push(event);
            }
        }
        events
    }
}

/// Normalizes a filesystem path for consistent matching between `EditorState` and `notify`.
///
/// Resolves relative paths against `std::env::current_dir()`, canonicalizes the longest
/// existing ancestor, appends lexically normalized tail components (`.`, `..`), and on
/// Windows strips `\\?\` verbatim prefixes.
#[must_use]
pub fn normalize_watch_path(path: &Path) -> PathBuf {
    let abs = if path.is_relative() {
        match std::env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    } else {
        path.to_path_buf()
    };

    let lexical = lexical_normalize(&abs);

    let mut canonical_base: Option<PathBuf> = None;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = lexical.as_path();

    loop {
        if let Ok(canon) = std::fs::canonicalize(cur) {
            canonical_base = Some(canon);
            break;
        }
        match cur.file_name() {
            Some(name) => {
                tail.push(name.to_os_string());
                match cur.parent() {
                    Some(parent) => cur = parent,
                    None => break,
                }
            }
            None => break,
        }
    }

    let resolved = match canonical_base {
        Some(mut base) => {
            for comp in tail.into_iter().rev() {
                base.push(comp);
            }
            base
        }
        None => lexical,
    };

    #[cfg(windows)]
    let resolved = strip_windows_verbatim(&resolved);

    resolved
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_)) | None
                ) {
                    out.pop();
                }
            }
            Component::Normal(part) => out.push(part),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

#[cfg(windows)]
fn strip_windows_verbatim(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

/// Ignore-safe, non-recursive filesystem watcher with reference-counted directory
/// watches, deterministic debouncing, and self-save suppression.
pub struct FileWatcher {
    watcher: RecommendedWatcher,
    raw_rx: Receiver<notify::Result<notify::Event>>,
    debounce: DebounceQueue,
    dir_refcounts: BTreeMap<PathBuf, usize>,
    watched_files: BTreeMap<PathBuf, Option<PathBuf>>,
    watched_git_dirs: BTreeSet<PathBuf>,
    watched_themes_dirs: BTreeSet<PathBuf>,
    suppressed_saves: BTreeMap<PathBuf, Instant>,
}

impl std::fmt::Debug for FileWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileWatcher")
            .field("dir_refcounts", &self.dir_refcounts)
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
            watcher,
            raw_rx,
            debounce: DebounceQueue::new(debounce),
            dir_refcounts: BTreeMap::new(),
            watched_files: BTreeMap::new(),
            watched_git_dirs: BTreeSet::new(),
            watched_themes_dirs: BTreeSet::new(),
            suppressed_saves: BTreeMap::new(),
        })
    }

    fn acquire_dir_watch(&mut self, norm_dir: &Path) -> Result<(), WatcherError> {
        let count = self.dir_refcounts.get(norm_dir).copied().unwrap_or(0);
        if count == 0 {
            self.watcher.watch(norm_dir, RecursiveMode::NonRecursive)?;
        }
        self.dir_refcounts.insert(norm_dir.to_path_buf(), count + 1);
        Ok(())
    }

    fn release_dir_watch(&mut self, norm_dir: &Path) -> Result<(), WatcherError> {
        let Some(count) = self.dir_refcounts.get(norm_dir).copied() else {
            return Ok(());
        };
        if count <= 1 {
            self.dir_refcounts.remove(norm_dir);
            if let Err(err) = self.watcher.unwatch(norm_dir)
                && !matches!(err.kind, notify::ErrorKind::WatchNotFound)
            {
                return Err(WatcherError::Notify(err));
            }
        } else {
            self.dir_refcounts.insert(norm_dir.to_path_buf(), count - 1);
        }
        Ok(())
    }

    /// Registers an open buffer file for ignore-safe parent-directory watching.
    ///
    /// Watches the file's parent directory with [`RecursiveMode::NonRecursive`]
    /// using reference counting so multiple open files in the same directory share
    /// a single OS watch.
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

        let watched_parent = if parent.is_dir() {
            self.acquire_dir_watch(&parent)?;
            Some(parent)
        } else {
            None
        };

        self.watched_files.insert(norm, watched_parent);
        Ok(())
    }

    /// Unregisters an open buffer file and decrements its parent directory watch refcount.
    pub fn unwatch_buffer_file(&mut self, path: &Path) -> Result<(), WatcherError> {
        let norm = normalize_watch_path(path);
        let Some(maybe_parent) = self.watched_files.remove(&norm) else {
            return Ok(());
        };
        if let Some(parent) = maybe_parent {
            self.release_dir_watch(&parent)?;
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
        self.acquire_dir_watch(&norm)?;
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
        self.acquire_dir_watch(&norm)?;
        self.watched_themes_dirs.insert(norm);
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
        self.dir_refcounts.len()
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

    fn ingest_raw_event(&mut self, event: &notify::Event, now: Instant) {
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }

        match event.kind {
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if event.paths.len() >= 2 => {
                let from_norm = normalize_watch_path(&event.paths[0]);
                if !from_norm.exists() {
                    self.classify_and_push(from_norm, true, now);
                }
                let to_norm = normalize_watch_path(&event.paths[1]);
                self.classify_and_push(to_norm, false, now);
            }
            EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
                for path in &event.paths {
                    let norm = normalize_watch_path(path);
                    let removed = !norm.exists();
                    self.classify_and_push(norm, removed, now);
                }
            }
            EventKind::Remove(_) => {
                for path in &event.paths {
                    let norm = normalize_watch_path(path);
                    let removed = !norm.exists();
                    self.classify_and_push(norm, removed, now);
                }
            }
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any | EventKind::Other => {
                for path in &event.paths {
                    let norm = normalize_watch_path(path);
                    let removed = !norm.exists();
                    self.classify_and_push(norm, removed, now);
                }
            }
            EventKind::Access(_) => {}
        }
    }

    fn classify_and_push(&mut self, norm: PathBuf, removed: bool, now: Instant) {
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

/// Decision returned by [`evaluate_external_change`] for a buffer file modified on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileChangeDecision {
    /// Automatically reload the clean buffer from disk (`autoread = true`).
    Reload,
    /// Keep current buffer contents and display a non-destructive warning.
    WarnDirty(String),
    /// Ignore the event because it falls within a self-save suppression window.
    IgnoreSelfSave,
}

/// Evaluates Ruvi's `autoread` policy when an external modification is observed for `path`.
#[must_use]
pub fn evaluate_external_change(
    path: &Path,
    buffer_dirty: bool,
    autoread: bool,
    suppressed: bool,
) -> FileChangeDecision {
    if suppressed {
        return FileChangeDecision::IgnoreSelfSave;
    }
    if buffer_dirty {
        return FileChangeDecision::WarnDirty(format!(
            "WARN: {} changed on disk (buffer has unsaved changes)",
            path.display()
        ));
    }
    if autoread {
        FileChangeDecision::Reload
    } else {
        FileChangeDecision::WarnDirty(format!(
            "WARN: {} changed on disk (autoread disabled)",
            path.display()
        ))
    }
}
