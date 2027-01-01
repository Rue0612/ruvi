//! Dedicated cancellable background worker for picker file scans and live grep.
//!
//! The worker thread is spawned lazily on the first scan or grep request so
//! startup and non-file pickers (such as `PendingSource`) pay zero thread cost.
//! Between jobs the worker blocks on its condvar (`0%` idle CPU) and exits
//! cleanly when [`PickerWorker`] is dropped.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::file_index::FileIndex;
use crate::grep::{self, GrepResults, Needle};

/// Trailing debounce before live grep starts reading files on disk.
pub(crate) const GREP_DEBOUNCE: Duration = Duration::from_millis(60);

/// How the picker reaches the editor's event loop from its worker thread.
#[derive(Clone)]
pub struct Hooks {
    /// Asks the event loop to redraw once background results arrive.
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl Default for Hooks {
    fn default() -> Self {
        Self {
            wake: Arc::new(|| {}),
        }
    }
}

struct ScanJob {
    root: PathBuf,
    generation: u64,
}

struct GrepJob {
    index: Arc<FileIndex>,
    needle: Needle,
    only: Option<Vec<usize>>,
    generation: u64,
}

/// Completed work returned from the picker worker to the main UI thread.
pub(crate) enum WorkerResult {
    Scanned {
        root: PathBuf,
        index: Arc<FileIndex>,
        generation: u64,
    },
    Grepped {
        needle: Needle,
        results: GrepResults,
        generation: u64,
    },
}

struct WorkerInbox {
    pending_scan: Option<ScanJob>,
    pending_grep: Option<GrepJob>,
    grep_ready_at: Option<Instant>,
    grep_debounce: Duration,
    busy: bool,
    #[cfg(test)]
    paused: bool,
    shutdown: bool,
}

impl WorkerInbox {
    fn new(grep_debounce: Duration) -> Self {
        Self {
            pending_scan: None,
            pending_grep: None,
            grep_ready_at: None,
            grep_debounce,
            busy: false,
            #[cfg(test)]
            paused: false,
            shutdown: false,
        }
    }
}

struct WorkerShared {
    inbox: Mutex<WorkerInbox>,
    cond: Condvar,
    outbox: Mutex<Vec<WorkerResult>>,
    scan_gen: AtomicU64,
    grep_gen: AtomicU64,
    wake: Arc<dyn Fn() + Send + Sync>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Manages the picker's lazily spawned background worker thread.
pub(crate) struct PickerWorker {
    shared: Arc<WorkerShared>,
    handle: Option<JoinHandle<()>>,
}

impl PickerWorker {
    /// Creates an idle worker handle without spawning any thread yet.
    pub(crate) fn new(hooks: Hooks) -> Self {
        let shared = Arc::new(WorkerShared {
            inbox: Mutex::new(WorkerInbox::new(GREP_DEBOUNCE)),
            cond: Condvar::new(),
            outbox: Mutex::new(Vec::new()),
            scan_gen: AtomicU64::new(0),
            grep_gen: AtomicU64::new(0),
            wake: hooks.wake,
        });
        Self {
            shared,
            handle: None,
        }
    }

    /// Starts a cancellable background [`FileIndex::scan_cancellable`] for
    /// `root` and returns its generation.
    pub(crate) fn submit_scan(&mut self, root: PathBuf) -> u64 {
        let generation = self.shared.scan_gen.fetch_add(1, Ordering::AcqRel) + 1;
        self.ensure_started();
        if self.handle.is_some() {
            let mut inbox = lock(&self.shared.inbox);
            inbox.pending_scan = Some(ScanJob { root, generation });
            self.shared.cond.notify_all();
        }
        generation
    }

    /// Starts a cancellable, debounced background [`grep::search_cancellable`]
    /// and returns its generation.
    pub(crate) fn submit_grep(
        &mut self,
        index: Arc<FileIndex>,
        needle: Needle,
        only: Option<Vec<usize>>,
        immediate: bool,
    ) -> u64 {
        let generation = self.shared.grep_gen.fetch_add(1, Ordering::AcqRel) + 1;
        self.ensure_started();
        if self.handle.is_some() {
            let mut inbox = lock(&self.shared.inbox);
            let delay = if immediate {
                Duration::ZERO
            } else {
                inbox.grep_debounce
            };
            inbox.pending_grep = Some(GrepJob {
                index,
                needle,
                only,
                generation,
            });
            inbox.grep_ready_at = Some(Instant::now() + delay);
            self.shared.cond.notify_all();
        }
        generation
    }

    /// What asks the event loop to redraw.
    pub(crate) fn wake(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::clone(&self.shared.wake)
    }

    /// Cancels any in-flight or queued scan job.
    pub(crate) fn cancel_scan(&self) {
        self.shared.scan_gen.fetch_add(1, Ordering::AcqRel);
        lock(&self.shared.inbox).pending_scan = None;
    }

    /// Cancels any in-flight or queued grep job.
    pub(crate) fn cancel_grep(&self) {
        self.shared.grep_gen.fetch_add(1, Ordering::AcqRel);
        let mut inbox = lock(&self.shared.inbox);
        inbox.pending_grep = None;
        inbox.grep_ready_at = None;
    }

    /// Drains all completed results produced since the last call.
    pub(crate) fn take_results(&self) -> Vec<WorkerResult> {
        let mut outbox = lock(&self.shared.outbox);
        if outbox.is_empty() {
            return Vec::new();
        }
        std::mem::take(&mut *outbox)
    }

    /// `true` when the background worker thread has been spawned.
    #[cfg(test)]
    pub(crate) const fn is_started(&self) -> bool {
        self.handle.is_some()
    }

    /// `true` when no jobs are queued or executing on the worker thread.
    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        let inbox = lock(&self.shared.inbox);
        !inbox.busy && inbox.pending_scan.is_none() && inbox.pending_grep.is_none()
    }

    /// Blocks until the worker finishes all queued and active jobs.
    #[cfg(test)]
    pub(crate) fn wait_idle(&self) {
        if self.handle.is_none() {
            return;
        }
        let mut inbox = lock(&self.shared.inbox);
        while inbox.busy || inbox.pending_scan.is_some() || inbox.pending_grep.is_some() {
            inbox = self
                .shared
                .cond
                .wait(inbox)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    #[cfg(test)]
    pub(crate) fn set_grep_debounce(&self, debounce: Duration) {
        let mut inbox = lock(&self.shared.inbox);
        inbox.grep_debounce = debounce;
        if inbox.pending_grep.is_some() {
            inbox.grep_ready_at = Some(Instant::now() + debounce);
        }
        self.shared.cond.notify_all();
    }

    #[cfg(test)]
    pub(crate) fn set_paused(&self, paused: bool) {
        let mut inbox = lock(&self.shared.inbox);
        inbox.paused = paused;
        self.shared.cond.notify_all();
    }

    fn ensure_started(&mut self) {
        if self.handle.is_none() {
            let shared = Arc::clone(&self.shared);
            if let Ok(handle) = thread::Builder::new()
                .name("ruvi-picker-worker".to_owned())
                .spawn(move || worker_main(&shared))
            {
                self.handle = Some(handle);
            }
        }
    }
}

impl Drop for PickerWorker {
    fn drop(&mut self) {
        self.shared.scan_gen.fetch_add(1, Ordering::AcqRel);
        self.shared.grep_gen.fetch_add(1, Ordering::AcqRel);
        {
            let mut inbox = lock(&self.shared.inbox);
            inbox.pending_scan = None;
            inbox.pending_grep = None;
            inbox.grep_ready_at = None;
            #[cfg(test)]
            {
                inbox.paused = false;
            }
            inbox.shutdown = true;
            self.shared.cond.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

enum NextWork {
    Scan(ScanJob),
    Grep(GrepJob),
    Shutdown,
}

fn take_next_work(shared: &WorkerShared) -> NextWork {
    let mut inbox = lock(&shared.inbox);
    loop {
        if inbox.shutdown {
            return NextWork::Shutdown;
        }
        #[cfg(test)]
        if inbox.paused {
            inbox = shared
                .cond
                .wait(inbox)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            continue;
        }
        if let Some(scan) = inbox.pending_scan.take() {
            inbox.busy = true;
            return NextWork::Scan(scan);
        }
        if inbox.pending_grep.is_some() {
            if let Some(ready_at) = inbox.grep_ready_at {
                let now = Instant::now();
                if now < ready_at {
                    let (guard, _) = shared
                        .cond
                        .wait_timeout(inbox, ready_at.saturating_duration_since(now))
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    inbox = guard;
                    continue;
                }
            }
            if let Some(grep) = inbox.pending_grep.take() {
                inbox.grep_ready_at = None;
                inbox.busy = true;
                return NextWork::Grep(grep);
            }
        }
        inbox = shared
            .cond
            .wait(inbox)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}

fn finish_work(shared: &WorkerShared, result: Option<WorkerResult>) {
    if let Some(result) = result {
        lock(&shared.outbox).push(result);
        (shared.wake)();
    }
    lock(&shared.inbox).busy = false;
    shared.cond.notify_all();
}

fn worker_main(shared: &WorkerShared) {
    loop {
        match take_next_work(shared) {
            NextWork::Shutdown => break,
            NextWork::Scan(job) => {
                let index = FileIndex::scan_cancellable(&job.root, false, || {
                    shared.scan_gen.load(Ordering::Acquire) != job.generation
                });
                let result = index
                    .filter(|_| shared.scan_gen.load(Ordering::Acquire) == job.generation)
                    .map(|index| WorkerResult::Scanned {
                        root: job.root,
                        index: Arc::new(index),
                        generation: job.generation,
                    });
                finish_work(shared, result);
            }
            NextWork::Grep(job) => {
                let results =
                    grep::search_cancellable(&job.index, &job.needle, job.only.as_deref(), || {
                        shared.grep_gen.load(Ordering::Acquire) != job.generation
                    });
                let result = results
                    .filter(|_| shared.grep_gen.load(Ordering::Acquire) == job.generation)
                    .map(|results| WorkerResult::Grepped {
                        needle: job.needle,
                        results,
                        generation: job.generation,
                    });
                finish_work(shared, result);
            }
        }
    }
}
