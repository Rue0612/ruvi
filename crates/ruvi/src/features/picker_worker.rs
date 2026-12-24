//! Background worker for [`super::Picker`]: scans the project's file index and
//! runs live grep off the UI thread, cancelling stale work cooperatively.

use std::any::Any;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::Picker;
use super::files::FilesSource;
use super::grep::{GrepDispatch, GrepSource};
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

/// Which picker mode requested a file-index scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScanKind {
    Files,
    Grep,
}

pub(crate) struct ScanJob {
    session: u64,
    kind: ScanKind,
    root: PathBuf,
}

pub(crate) struct GrepJob {
    pub(crate) session: u64,
    pub(crate) query_gen: u64,
    pub(crate) index: Arc<FileIndex>,
    pub(crate) needle: Needle,
    pub(crate) only: Option<Vec<usize>>,
}

/// Completed work sent back from the worker thread to the picker.
pub(crate) enum WorkerEvent {
    FilesScanned {
        session: u64,
        index: Arc<FileIndex>,
    },
    GrepIndexScanned {
        session: u64,
        index: Arc<FileIndex>,
    },
    GrepSearched {
        session: u64,
        query_gen: u64,
        needle: Needle,
        results: GrepResults,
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
    outbox: Mutex<Vec<WorkerEvent>>,
    session_gen: AtomicU64,
    query_gen: AtomicU64,
    wake: Arc<dyn Fn() + Send + Sync>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Owns the lazily-spawned background search thread.
pub(crate) struct PickerWorker {
    shared: Arc<WorkerShared>,
    handle: Option<JoinHandle<()>>,
}

impl PickerWorker {
    /// Spawns the background worker thread. Returns `None` if thread creation fails.
    pub(crate) fn spawn(hooks: &Hooks, grep_debounce: Duration) -> Option<Self> {
        let shared = Arc::new(WorkerShared {
            inbox: Mutex::new(WorkerInbox::new(grep_debounce)),
            cond: Condvar::new(),
            outbox: Mutex::new(Vec::new()),
            session_gen: AtomicU64::new(0),
            query_gen: AtomicU64::new(0),
            wake: Arc::clone(&hooks.wake),
        });
        let worker_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("ruvi-picker-worker".to_owned())
            .spawn(move || worker_main(&worker_shared))
            .ok()?;
        Some(Self {
            shared,
            handle: Some(handle),
        })
    }

    /// Starts a new picker session, cancelling any in-flight scan or grep.
    pub(crate) fn start_session(&self) -> u64 {
        let session = self.shared.session_gen.fetch_add(1, Ordering::AcqRel) + 1;
        self.shared.query_gen.fetch_add(1, Ordering::AcqRel);
        let mut inbox = lock(&self.shared.inbox);
        inbox.pending_scan = None;
        inbox.pending_grep = None;
        inbox.grep_ready_at = None;
        drop(inbox);
        lock(&self.shared.outbox).clear();
        session
    }

    /// Cancels any active or queued work and drops queued index references.
    pub(crate) fn cancel_session(&self) {
        let _ = self.start_session();
    }

    /// Queues a directory scan for `root` under `session`.
    pub(crate) fn enqueue_scan(&self, session: u64, kind: ScanKind, root: PathBuf) {
        let mut inbox = lock(&self.shared.inbox);
        inbox.pending_scan = Some(ScanJob {
            session,
            kind,
            root,
        });
        self.shared.cond.notify_all();
    }

    /// Advances the grep query generation and drops any queued grep request.
    pub(crate) fn next_query_gen(&self) -> u64 {
        let query_gen = self.shared.query_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let mut inbox = lock(&self.shared.inbox);
        inbox.pending_grep = None;
        inbox.grep_ready_at = None;
        query_gen
    }

    /// Queues a live grep search, coalescing with any pending grep job.
    pub(crate) fn enqueue_grep(&self, job: GrepJob, immediate: bool) {
        let mut inbox = lock(&self.shared.inbox);
        let delay = if immediate {
            Duration::ZERO
        } else {
            inbox.grep_debounce
        };
        inbox.pending_grep = Some(job);
        inbox.grep_ready_at = Some(Instant::now() + delay);
        self.shared.cond.notify_all();
    }

    /// Drains all completed events produced since the last call.
    pub(crate) fn take_events(&self) -> Vec<WorkerEvent> {
        let mut outbox = lock(&self.shared.outbox);
        if outbox.is_empty() {
            return Vec::new();
        }
        std::mem::take(&mut *outbox)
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

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        let inbox = lock(&self.shared.inbox);
        !inbox.busy && inbox.pending_scan.is_none() && inbox.pending_grep.is_none()
    }

    #[cfg(test)]
    pub(crate) fn wait_idle(&self) {
        let mut inbox = lock(&self.shared.inbox);
        while inbox.busy || inbox.pending_scan.is_some() || inbox.pending_grep.is_some() {
            inbox = self
                .shared
                .cond
                .wait(inbox)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

impl Drop for PickerWorker {
    fn drop(&mut self) {
        self.shared.session_gen.fetch_add(1, Ordering::AcqRel);
        self.shared.query_gen.fetch_add(1, Ordering::AcqRel);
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

fn finish_work(shared: &WorkerShared, event: Option<WorkerEvent>) {
    let mut notify_ui = false;
    if let Some(event) = event {
        lock(&shared.outbox).push(event);
        notify_ui = true;
    }
    {
        let mut inbox = lock(&shared.inbox);
        inbox.busy = false;
        shared.cond.notify_all();
    }
    if notify_ui {
        (shared.wake)();
    }
}

fn worker_main(shared: &WorkerShared) {
    loop {
        match take_next_work(shared) {
            NextWork::Shutdown => break,
            NextWork::Scan(job) => {
                let index = FileIndex::scan_cancellable(&job.root, false, || {
                    shared.session_gen.load(Ordering::Acquire) != job.session
                });
                let event = index
                    .filter(|_| shared.session_gen.load(Ordering::Acquire) == job.session)
                    .map(|index| {
                        let index = Arc::new(index);
                        match job.kind {
                            ScanKind::Files => WorkerEvent::FilesScanned {
                                session: job.session,
                                index,
                            },
                            ScanKind::Grep => WorkerEvent::GrepIndexScanned {
                                session: job.session,
                                index,
                            },
                        }
                    });
                finish_work(shared, event);
            }
            NextWork::Grep(job) => {
                let results =
                    grep::search_cancellable(&job.index, &job.needle, job.only.as_deref(), || {
                        shared.session_gen.load(Ordering::Acquire) != job.session
                            || shared.query_gen.load(Ordering::Acquire) != job.query_gen
                    });
                let event = results
                    .filter(|_| {
                        shared.session_gen.load(Ordering::Acquire) == job.session
                            && shared.query_gen.load(Ordering::Acquire) == job.query_gen
                    })
                    .map(|results| WorkerEvent::GrepSearched {
                        session: job.session,
                        query_gen: job.query_gen,
                        needle: job.needle,
                        results,
                    });
                finish_work(shared, event);
            }
        }
    }
}

impl Picker {
    /// Spawns the background worker on first use.
    pub(super) fn ensure_worker(&self) {
        let mut slot = self.worker.borrow_mut();
        if slot.is_none() {
            #[cfg(test)]
            let debounce = self.grep_debounce.get();
            #[cfg(not(test))]
            let debounce = GREP_DEBOUNCE;
            *slot = PickerWorker::spawn(&self.hooks, debounce);
        }
    }

    /// Drains any completed background results into the active source.
    pub(crate) fn sync_worker(&self) {
        let events = {
            let worker = self.worker.borrow();
            worker.as_ref().map(PickerWorker::take_events)
        };
        let Some(events) = events else {
            return;
        };
        if events.is_empty() {
            return;
        }
        let mut source_slot = self.source.borrow_mut();
        let Some(source) = source_slot.as_deref_mut() else {
            return;
        };
        let any: &mut dyn Any = source;
        for event in events {
            match event {
                WorkerEvent::FilesScanned { session, index }
                    if session == self.session_gen.get() =>
                {
                    if let Some(files) = any.downcast_mut::<FilesSource>() {
                        files.set_index(index, &self.query);
                        self.selected.set(0);
                        self.scroll.set(0);
                    }
                }
                WorkerEvent::GrepIndexScanned { session, index }
                    if session == self.session_gen.get() =>
                {
                    if let Some(grep) = any.downcast_mut::<GrepSource>() {
                        grep.set_index(index);
                        if !self.query.is_empty() {
                            self.dispatch_grep(grep, true);
                        }
                        self.selected.set(0);
                        self.scroll.set(0);
                    }
                }
                WorkerEvent::GrepSearched {
                    session,
                    query_gen,
                    needle,
                    results,
                } if session == self.session_gen.get() && query_gen == self.query_gen.get() => {
                    if let Some(grep) = any.downcast_mut::<GrepSource>() {
                        grep.set_results(needle, results);
                        self.selected.set(0);
                        self.scroll.set(0);
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn dispatch_grep(&self, grep: &mut GrepSource, immediate: bool) {
        match grep.prepare_search(&self.query) {
            GrepDispatch::Clear => {
                if let Some(worker) = self.worker.borrow().as_ref() {
                    self.query_gen.set(worker.next_query_gen());
                }
            }
            GrepDispatch::WaitForIndex => {}
            GrepDispatch::Search {
                index,
                needle,
                only,
            } => {
                let worker = self.worker.borrow();
                if let Some(worker) = worker.as_ref() {
                    let query_gen = worker.next_query_gen();
                    self.query_gen.set(query_gen);
                    worker.enqueue_grep(
                        GrepJob {
                            session: self.session_gen.get(),
                            query_gen,
                            index,
                            needle,
                            only,
                        },
                        immediate,
                    );
                } else {
                    let results = crate::grep::search(&index, &needle, only.as_deref());
                    grep.set_results(needle, results);
                }
            }
        }
    }
}
