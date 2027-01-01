//! Shared per-root cache and bounded background worker for review manifest
//! discovery ([`BuildFiles::of_project`]).
//!
//! At most one background worker thread is spawned lazily on the first scan
//! request. Between jobs it blocks on a condvar (`0%` idle CPU), cancels
//! invalidated or shutdown walks promptly, and delivers completed scans to the
//! main TUI event loop via [`AppEvent::ReviewManifestsScanned`].

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

use ruvi_core::editor::EditorState;
use ruvi_protocols::plugin::ReviewAppliedFile;

use super::arrivals::review_of;
use super::host_ui::PluginUi;
use super::review_actions::{ReviewAt, ReviewCommand};
use super::review_runs::{BuildFiles, MANIFEST_NAME};
use crate::AppEvent;

/// Shown on the command line while a finish request waits for a background
/// manifest scan to complete.
pub(super) const CHECKING_MANIFESTS: &str = "Checking project manifests…";

/// Completed background scan of `Cargo.toml` manifests under `root`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestScanResult {
    pub(super) root: PathBuf,
    pub(super) generation: u64,
    pub(super) build_files: BuildFiles,
}

/// A finish request paused until the background manifest scan for `root`
/// completes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingFinish {
    pub(super) review: ReviewAt,
    pub(super) root: PathBuf,
    pub(super) after_last: bool,
}

#[derive(Debug, Default)]
struct RootEntry {
    generation: u64,
    cached: Option<BuildFiles>,
    in_flight: Option<Arc<AtomicBool>>,
}

struct ScanJob {
    root: PathBuf,
    generation: u64,
    cancel: Arc<AtomicBool>,
    sender: SyncSender<AppEvent>,
}

#[derive(Default)]
struct WorkerInbox {
    queue: VecDeque<ScanJob>,
    current_cancel: Option<Arc<AtomicBool>>,
    shutdown: bool,
}

struct WorkerShared {
    inbox: Mutex<WorkerInbox>,
    cond: Condvar,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Lazily spawned single-thread worker that executes [`BuildFiles`] scans off
/// the main TUI event loop.
struct ManifestWorker {
    shared: Arc<WorkerShared>,
    handle: Option<JoinHandle<()>>,
}

impl Default for ManifestWorker {
    fn default() -> Self {
        Self {
            shared: Arc::new(WorkerShared {
                inbox: Mutex::new(WorkerInbox::default()),
                cond: Condvar::new(),
            }),
            handle: None,
        }
    }
}

impl fmt::Debug for ManifestWorker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManifestWorker")
            .field("started", &self.handle.is_some())
            .finish_non_exhaustive()
    }
}

impl ManifestWorker {
    fn submit(&mut self, job: ScanJob) {
        self.ensure_started();
        if self.handle.is_some() {
            let mut inbox = lock(&self.shared.inbox);
            inbox.queue.push_back(job);
            self.shared.cond.notify_one();
        }
    }

    fn ensure_started(&mut self) {
        if self.handle.is_some() {
            return;
        }
        let shared = Arc::clone(&self.shared);
        match thread::Builder::new()
            .name("ruvi-manifests".to_owned())
            .spawn(move || worker_loop(&shared))
        {
            Ok(handle) => self.handle = Some(handle),
            Err(err) => {
                log::warn!(target: "ruvi::review", "manifest worker failed to start: {err}");
            }
        }
    }
}

impl Drop for ManifestWorker {
    fn drop(&mut self) {
        {
            let mut inbox = lock(&self.shared.inbox);
            inbox.shutdown = true;
            inbox.queue.clear();
            if let Some(cancel) = inbox.current_cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.shared.cond.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn worker_loop(shared: &WorkerShared) {
    loop {
        let job = {
            let mut inbox = lock(&shared.inbox);
            loop {
                if inbox.shutdown {
                    return;
                }
                if let Some(job) = inbox.queue.pop_front() {
                    if job.cancel.load(Ordering::Relaxed) {
                        continue;
                    }
                    inbox.current_cancel = Some(Arc::clone(&job.cancel));
                    break job;
                }
                inbox = shared
                    .cond
                    .wait(inbox)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        };

        let scanned = BuildFiles::of_project_cancellable(&job.root, &job.cancel);

        {
            let mut inbox = lock(&shared.inbox);
            inbox.current_cancel = None;
        }

        if let Some(build_files) = scanned
            && !job.cancel.load(Ordering::Relaxed)
        {
            let result = ManifestScanResult {
                root: job.root,
                generation: job.generation,
                build_files,
            };
            let _ = job
                .sender
                .send(AppEvent::ReviewManifestsScanned(Box::new(result)));
        }
    }
}

/// Shared per-root cache of [`BuildFiles`] owned by [`PluginUi`].
#[derive(Default)]
pub(super) struct ManifestCache {
    entries: BTreeMap<PathBuf, RootEntry>,
    worker: ManifestWorker,
    event_tx: Option<SyncSender<AppEvent>>,
    #[cfg(test)]
    scan_requests: usize,
}

impl fmt::Debug for ManifestCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManifestCache")
            .field("entries", &self.entries.len())
            .field("worker", &self.worker)
            .field("has_event_tx", &self.event_tx.is_some())
            .finish_non_exhaustive()
    }
}

impl ManifestCache {
    /// Attaches the main event-loop channel used to deliver completed scans.
    pub(super) fn set_event_tx(&mut self, tx: SyncSender<AppEvent>) {
        self.event_tx = Some(tx);
    }

    /// Whether asynchronous background delivery is configured.
    pub(super) const fn has_event_tx(&self) -> bool {
        self.event_tx.is_some()
    }

    /// Returns cached [`BuildFiles`] for `root` if warm. Otherwise coalesces
    /// with an in-flight scan or enqueues one on the background worker (when
    /// an event channel is attached) and returns `None`.
    pub(super) fn get_or_request(&mut self, root: &Path) -> Option<&BuildFiles> {
        if self
            .entries
            .get(root)
            .is_some_and(|entry| entry.cached.is_some())
        {
            return self.entries.get(root).and_then(|e| e.cached.as_ref());
        }
        let sender = self.event_tx.clone()?;
        let entry = self.entries.entry(root.to_path_buf()).or_default();
        if entry.in_flight.is_none() {
            let cancel = Arc::new(AtomicBool::new(false));
            entry.in_flight = Some(Arc::clone(&cancel));
            let generation = entry.generation;
            #[cfg(test)]
            {
                self.scan_requests += 1;
            }
            self.worker.submit(ScanJob {
                root: root.to_path_buf(),
                generation,
                cancel,
                sender,
            });
        }
        None
    }

    /// Synchronous fallback used only when no event loop channel is attached
    /// (headless unit tests constructing `PluginUi::default()`).
    pub(super) fn get_or_scan_sync(&mut self, root: &Path) -> &BuildFiles {
        let entry = self.entries.entry(root.to_path_buf()).or_default();
        entry
            .cached
            .get_or_insert_with(|| BuildFiles::of_project(root))
    }

    /// Stores a completed background scan if it matches the root's current
    /// generation. Returns the updated root, or `None` if the result was stale.
    pub(super) fn apply_result(&mut self, result: ManifestScanResult) -> Option<PathBuf> {
        let entry = self.entries.get_mut(&result.root)?;
        if entry.generation != result.generation {
            return None;
        }
        entry.in_flight = None;
        entry.cached = Some(result.build_files);
        Some(result.root)
    }

    /// Invalidates every cached or in-flight root that covers `path`, bumping
    /// its generation and cancelling any active scan.
    pub(super) fn invalidate_covering(&mut self, path: &Path) -> Vec<PathBuf> {
        let mut invalidated = Vec::new();
        for (root, entry) in &mut self.entries {
            if root.as_os_str().is_empty() || path.starts_with(root) {
                entry.generation = entry.generation.wrapping_add(1);
                entry.cached = None;
                if let Some(cancel) = entry.in_flight.take() {
                    cancel.store(true, Ordering::Relaxed);
                }
                invalidated.push(root.clone());
            }
        }
        invalidated
    }

    /// Evicts entries not satisfying `keep`, cancelling any in-flight scan.
    pub(super) fn retain_roots(&mut self, keep: impl Fn(&Path) -> bool) {
        self.entries.retain(|root, entry| {
            if keep(root) {
                true
            } else {
                if let Some(cancel) = entry.in_flight.take() {
                    cancel.store(true, Ordering::Relaxed);
                }
                false
            }
        });
    }

    #[cfg(test)]
    pub(super) fn contains(&self, root: &Path) -> bool {
        self.entries.get(root).is_some_and(|e| e.cached.is_some())
    }

    #[cfg(test)]
    pub(super) fn is_in_flight(&self, root: &Path) -> bool {
        self.entries
            .get(root)
            .is_some_and(|e| e.in_flight.is_some())
    }

    #[cfg(test)]
    pub(super) const fn scan_requests(&self) -> usize {
        self.scan_requests
    }

    #[cfg(test)]
    pub(super) fn entry_count(&self) -> usize {
        self.entries.len()
    }
}

impl PluginUi {
    /// Connects the shared manifest cache to the main TUI event loop.
    pub(crate) fn set_manifest_event_tx(&mut self, tx: SyncSender<AppEvent>) {
        self.manifests.set_event_tx(tx);
    }

    /// Applies a completed background manifest scan: caches the result, clears
    /// cached map marks for affected tabs, and resumes any still-current
    /// pending finish request for that root.
    pub(crate) fn on_manifests_scanned(
        &mut self,
        result: ManifestScanResult,
        editor: &mut EditorState,
    ) -> (bool, Option<ReviewCommand>) {
        let Some(root) = self.manifests.apply_result(result) else {
            return (false, None);
        };
        self.clear_map_marks_for_root(&root);
        let command = self.resume_pending_finish(&root, editor);
        (true, command)
    }

    /// Invalidates cached manifests when a finished review wrote or deleted a
    /// `Cargo.toml` file.
    pub(super) fn invalidate_manifest_paths(&mut self, applied: &[ReviewAppliedFile]) {
        for file in applied {
            let touched = file.accepted_hunks > 0 || file.deleted;
            if !touched {
                continue;
            }
            let Some(path) = file.path.as_deref().map(Path::new) else {
                continue;
            };
            let is_manifest = path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(MANIFEST_NAME));
            if is_manifest {
                for root in self.manifests.invalidate_covering(path) {
                    self.clear_map_marks_for_root(&root);
                }
            }
        }
    }

    /// Evicts cached manifest entries whose roots are no longer referenced by
    /// any open review or pending finish request.
    pub(super) fn evict_unused_manifests(&mut self) {
        let open_roots: Vec<PathBuf> = self
            .reviews
            .store()
            .sessions()
            .iter()
            .map(|s| s.root.clone())
            .collect();
        let pending_root = self.pending_finish.as_ref().map(|p| p.root.clone());
        self.manifests.retain_roots(|root| {
            open_roots.iter().any(|open| open.starts_with(root))
                || pending_root.as_deref() == Some(root)
        });
    }

    /// Clears `tab.marked` for every map tab whose review belongs to `root`.
    fn clear_map_marks_for_root(&mut self, root: &Path) {
        for tab in &mut self.maps.tabs {
            let review_id = self
                .flows
                .sessions()
                .iter()
                .find(|s| s.id == tab.flow)
                .and_then(review_of);
            let matches = review_id.is_some_and(|id| {
                self.reviews
                    .store()
                    .sessions()
                    .iter()
                    .any(|r| r.id == id && r.root.starts_with(root))
            });
            if matches {
                tab.marked = None;
            }
        }
    }

    /// Completes a pending finish request waiting on `root` if the review is
    /// still at the same `ReviewAt` revision and not already being sent.
    fn resume_pending_finish(
        &mut self,
        root: &Path,
        editor: &mut EditorState,
    ) -> Option<ReviewCommand> {
        let waiting = self
            .pending_finish
            .as_ref()
            .is_some_and(|pending| pending.root == root);
        if !waiting {
            return None;
        }
        let pending = self.pending_finish.take()?;
        let _ = self.sync_reviews(editor);
        if !self.is_current(pending.review) || self.reviews.is_being_sent(pending.review.id()) {
            return None;
        }
        let mut command = self.ask_again(pending.review.id(), editor, pending.after_last);
        if let ReviewCommand::ConfirmFinish { by_itself, .. } = &mut command {
            *by_itself = true;
        }
        Some(command)
    }
}

#[cfg(test)]
#[path = "manifest_cache_tests.rs"]
mod tests;
