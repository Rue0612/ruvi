//! Dedicated cancellable background worker for picker file scans and live grep.
//!
//! The worker thread is spawned lazily on the first scan or grep request so
//! startup and non-file pickers (such as `PendingSource`) pay zero thread cost.
//! Between jobs the worker blocks on its job channel (`0%` idle CPU) and exits
//! cleanly when [`PickerWorker`] is dropped.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::file_index::FileIndex;
use crate::grep::{self, GrepResults, Needle};

/// Work submitted from the main UI thread to the picker worker.
enum WorkerJob {
    Scan {
        root: PathBuf,
        generation: u64,
    },
    Grep {
        index: Arc<FileIndex>,
        needle: Needle,
        only: Option<Vec<usize>>,
        generation: u64,
    },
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

struct WorkerHandle {
    job_tx: Sender<WorkerJob>,
    result_rx: Receiver<WorkerResult>,
}

/// Manages the picker's lazily spawned background worker thread.
pub(crate) struct PickerWorker {
    wake: Arc<dyn Fn() + Send + Sync>,
    scan_gen: Arc<AtomicU64>,
    grep_gen: Arc<AtomicU64>,
    in_flight: Arc<AtomicUsize>,
    handle: Option<WorkerHandle>,
}

impl PickerWorker {
    /// Creates an idle worker handle without spawning any thread yet.
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            wake,
            scan_gen: Arc::new(AtomicU64::new(0)),
            grep_gen: Arc::new(AtomicU64::new(0)),
            in_flight: Arc::new(AtomicUsize::new(0)),
            handle: None,
        }
    }

    /// Starts a background [`FileIndex::scan`] for `root` and returns its generation.
    pub(crate) fn submit_scan(&mut self, root: PathBuf) -> u64 {
        let generation = self.scan_gen.fetch_add(1, Ordering::Relaxed) + 1;
        self.submit_job(WorkerJob::Scan { root, generation });
        generation
    }

    /// Starts a cancellable background [`grep::search_cancellable`] and returns its generation.
    pub(crate) fn submit_grep(
        &mut self,
        index: Arc<FileIndex>,
        needle: Needle,
        only: Option<Vec<usize>>,
    ) -> u64 {
        let generation = self.grep_gen.fetch_add(1, Ordering::Relaxed) + 1;
        self.submit_job(WorkerJob::Grep {
            index,
            needle,
            only,
            generation,
        });
        generation
    }

    fn submit_job(&mut self, job: WorkerJob) {
        self.ensure_started();
        let Some(handle) = self.handle.as_ref() else {
            return;
        };
        self.in_flight.fetch_add(1, Ordering::AcqRel);
        if handle.job_tx.send(job).is_err() {
            self.in_flight.fetch_sub(1, Ordering::Release);
        }
    }

    /// Cancels any in-flight or queued grep job by advancing the grep generation.
    pub(crate) fn cancel_grep(&self) {
        self.grep_gen.fetch_add(1, Ordering::Relaxed);
    }

    /// Returns the next completed result without blocking, if any.
    pub(crate) fn try_recv(&self) -> Option<WorkerResult> {
        self.handle.as_ref()?.result_rx.try_recv().ok()
    }

    /// `true` when the background worker thread has been spawned.
    #[cfg(test)]
    pub(crate) const fn is_started(&self) -> bool {
        self.handle.is_some()
    }

    /// `true` when no jobs are queued or executing on the worker thread.
    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.in_flight.load(Ordering::Acquire) == 0
    }

    fn ensure_started(&mut self) {
        if self.handle.is_none() {
            let (job_tx, job_rx) = mpsc::channel();
            let (result_tx, result_rx) = mpsc::channel();
            let wake = Arc::clone(&self.wake);
            let scan_gen = Arc::clone(&self.scan_gen);
            let grep_gen = Arc::clone(&self.grep_gen);
            let in_flight = Arc::clone(&self.in_flight);
            let spawned = thread::Builder::new()
                .name("ruvi-picker-worker".to_owned())
                .spawn(move || {
                    worker_loop(&job_rx, &result_tx, &wake, &scan_gen, &grep_gen, &in_flight);
                });
            if spawned.is_ok() {
                self.handle = Some(WorkerHandle { job_tx, result_rx });
            }
        }
    }
}

fn worker_loop(
    job_rx: &Receiver<WorkerJob>,
    result_tx: &Sender<WorkerResult>,
    wake: &Arc<dyn Fn() + Send + Sync>,
    scan_gen: &AtomicU64,
    grep_gen: &AtomicU64,
    in_flight: &AtomicUsize,
) {
    while let Ok(job) = job_rx.recv() {
        match job {
            WorkerJob::Scan { root, generation } => {
                if scan_gen.load(Ordering::Relaxed) == generation {
                    let index = Arc::new(FileIndex::scan(&root, false));
                    let sent = result_tx
                        .send(WorkerResult::Scanned {
                            root,
                            index,
                            generation,
                        })
                        .is_ok();
                    if sent {
                        wake();
                    }
                }
            }
            WorkerJob::Grep {
                index,
                needle,
                only,
                generation,
            } => {
                if grep_gen.load(Ordering::Relaxed) == generation {
                    let cancelled = || grep_gen.load(Ordering::Relaxed) != generation;
                    if let Some(results) =
                        grep::search_cancellable(&index, &needle, only.as_deref(), cancelled)
                        && grep_gen.load(Ordering::Relaxed) == generation
                        && result_tx
                            .send(WorkerResult::Grepped {
                                needle,
                                results,
                                generation,
                            })
                            .is_ok()
                    {
                        wake();
                    }
                }
            }
        }
        in_flight.fetch_sub(1, Ordering::Release);
    }
}
