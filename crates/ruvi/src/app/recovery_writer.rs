//! The thread that writes and removes recovery copies, so a large file or a
//! slow disk never holds up typing.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::JoinHandle;

use ropey::Rope;
use ruvi_core::persistence::{
    PersistenceError, RecoveryRecord, RopeText, current_hostname, remove_recovery_copy,
    rope_sha256, unix_now_secs, write_recovery_record,
};

use crate::AppEvent;

/// One change to the copies on disk.
#[derive(Debug)]
pub(super) enum Job {
    /// Writes a copy, replacing the one at the same path.
    Write(Snapshot),
    /// Removes the copy at this path.
    Remove(PathBuf),
}

/// The unsaved text of one file. Cloning a [`Rope`] is cheap.
#[derive(Debug)]
pub(super) struct Snapshot {
    /// Where the copy goes.
    pub(super) copy: PathBuf,
    /// The file the text belongs to.
    pub(super) target: PathBuf,
    /// The text the file had when it was last read or saved.
    pub(super) saved: Option<Rope>,
    /// The unsaved text.
    pub(super) text: Rope,
    /// The cursor, as a `char` offset in `text`.
    pub(super) cursor: usize,
}

impl Job {
    const fn copy(&self) -> &PathBuf {
        match self {
            Self::Write(snapshot) => &snapshot.copy,
            Self::Remove(copy) => copy,
        }
    }

    fn run(self) -> Result<(), PersistenceError> {
        let snapshot = match self {
            Self::Remove(copy) => return remove_recovery_copy(&copy),
            Self::Write(snapshot) => snapshot,
        };
        let record = RecoveryRecord {
            target_path: snapshot.target,
            pid: std::process::id(),
            hostname: current_hostname(),
            timestamp_unix_secs: unix_now_secs(),
            base_sha256: snapshot.saved.as_ref().map(rope_sha256).unwrap_or_default(),
            modified: true,
            content: RopeText(snapshot.text),
            cursor_char: snapshot.cursor,
        };
        write_recovery_record(&snapshot.copy, &record)
    }
}

/// Runs [`Job`]s in order on its own thread, which starts with the first one.
#[derive(Debug)]
pub(super) struct Writer {
    thread: Option<(Sender<Job>, JoinHandle<()>)>,
    events: SyncSender<AppEvent>,
}

impl Writer {
    pub(super) const fn new(events: SyncSender<AppEvent>) -> Self {
        Self {
            thread: None,
            events,
        }
    }

    /// Queues `job`.
    pub(super) fn send(&mut self, job: Job) {
        if self.thread.is_none() {
            let (jobs, queue) = mpsc::channel();
            let events = self.events.clone();
            match std::thread::Builder::new()
                .name("ruvi-recovery".to_owned())
                .spawn(move || work(&queue, &events))
            {
                Ok(handle) => self.thread = Some((jobs, handle)),
                Err(err) => tracing::warn!("cannot start the recovery thread: {err}"),
            }
        }
        if let Some((jobs, _)) = &self.thread {
            let _ = jobs.send(job);
        }
    }

    /// Waits until every queued job is done.
    pub(super) fn flush(&mut self) {
        if let Some((jobs, handle)) = self.thread.take() {
            drop(jobs);
            let _ = handle.join();
        }
    }
}

fn work(queue: &Receiver<Job>, events: &SyncSender<AppEvent>) {
    let mut reported = false;
    while let Ok(first) = queue.recv() {
        let mut jobs = vec![first];
        jobs.extend(queue.try_iter());
        while !jobs.is_empty() {
            let job = jobs.remove(0);
            // A newer job for the same copy makes this one pointless.
            if jobs.iter().any(|later| later.copy() == job.copy()) {
                continue;
            }
            let Err(err) = job.run() else { continue };
            tracing::warn!("recovery copy: {err}");
            if !reported {
                reported = true;
                let message = format!("Unsaved changes have no recovery copy: {err}");
                let _ = events.try_send(AppEvent::StatusMessage(message));
            }
        }
    }
}
