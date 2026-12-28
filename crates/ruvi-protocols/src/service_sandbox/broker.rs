//! Answers the requests of one service.

use std::io::{self, PipeReader, PipeWriter};
use std::os::fd::{AsFd, OwnedFd};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use rustix::fs::{FileType, OFlags, fcntl_getfl, fstat};
use ruvi_core::sandbox::{ServiceBubblewrap, ServiceGrants, Trampoline};
use ruvi_plugin_sdk::services::{Lines, SandboxAnswer, SandboxRequest, send_line};

use super::handover::Report;
use super::running::{Files, Running};

/// Sandboxes of one service at once.
pub const MAX_SANDBOXES: usize = 64;
/// How long a service may take to read an answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

/// Why a request didn't become a sandbox, in words for the service.
type Reason = String;

/// A checked connection's request, on its way to the thread that starts it.
struct Job {
    request: Box<SandboxRequest>,
    files: Files,
    started: Sender<Result<(Running, Report), Reason>>,
}

#[derive(Default)]
struct State {
    running: usize,
    /// Where jobs go, and what ends every sandbox when it closes. `None`
    /// after [`SandboxBroker::close`].
    open: Option<(Sender<Job>, PipeWriter)>,
}

/// Makes the sandboxes of one service.
pub struct SandboxBroker {
    state: Mutex<State>,
    ended: Condvar,
    closing: PipeReader,
}

impl SandboxBroker {
    /// A broker for the service that has `grants`.
    ///
    /// Every sandbox inherits the files that this process got from whoever
    /// started it, and nothing here can close them. So the process must have
    /// none before it makes a broker: `ruvi --services` closes them first of
    /// all (`close_open_files`), and each sandbox refuses to start with one
    /// (`refuse_open_files`).
    ///
    /// # Errors
    /// When its thread can't be started.
    pub fn new(
        bubblewrap: ServiceBubblewrap,
        trampoline: Trampoline,
        grants: ServiceGrants,
    ) -> io::Result<Arc<Self>> {
        let (closing, close) = io::pipe()?;
        let (jobs, todo) = channel();
        // bubblewrap ends with the thread that started it, so one thread
        // starts them all and lives as long as they do.
        thread::Builder::new()
            .name("service-sandboxes".to_owned())
            .spawn(move || start_all(&todo, &bubblewrap, &trampoline, &grants))?;
        Ok(Arc::new(Self {
            state: Mutex::new(State {
                running: 0,
                open: Some((jobs, close)),
            }),
            ended: Condvar::new(),
            closing,
        }))
    }

    /// Serves the connection of `lines`, whose first line was `request` with
    /// `descriptors` beside it, until its sandbox is gone. Blocks: each
    /// connection needs a thread.
    ///
    /// # Errors
    /// When the service can't be answered. Its sandbox is gone then too.
    pub fn serve(
        &self,
        lines: &Lines,
        request: Box<SandboxRequest>,
        descriptors: Vec<OwnedFd>,
    ) -> io::Result<()> {
        let connection = lines.stream();
        connection.set_write_timeout(Some(ANSWER_TIMEOUT))?;
        let answer = |answer: &SandboxAnswer| send_line(connection, answer, &[]);
        let refuse = |reason| answer(&SandboxAnswer::Refused { reason });
        let files = match standard_files(&request, descriptors) {
            Ok(files) => files,
            Err(reason) => return refuse(reason),
        };
        let (_place, jobs) = match self.enter() {
            Ok(entered) => entered,
            Err(reason) => return refuse(reason),
        };
        let (started, result) = channel();
        let job = Job {
            request,
            files,
            started,
        };
        // The thread is there while a sandbox is counted.
        let result = jobs.send(job).ok().and_then(|()| result.recv().ok());
        drop(jobs);
        let (running, report) = match result {
            Some(Ok(started)) => started,
            Some(Err(reason)) => return refuse(reason),
            None => return refuse("Ruvi is ending this service".to_owned()),
        };
        let said = answer(&SandboxAnswer::Started {});
        // A service that can't be told also closed the connection.
        let code = running.wait([connection.as_fd(), self.closing.as_fd()])?;
        said?;
        answer(&match report.failure()? {
            None => SandboxAnswer::Ended { code },
            Some(reason) => SandboxAnswer::Failed { reason },
        })
    }

    /// Ends every sandbox, waits until nothing of them is left, and starts no
    /// more. The service's next start must come after this.
    pub fn close(&self) {
        let mut state = self.lock();
        state.open = None;
        while state.running > 0 {
            state = self
                .ended
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Counts one more sandbox, until the returned value is dropped.
    fn enter(&self) -> Result<(Place<'_>, Sender<Job>), Reason> {
        let mut state = self.lock();
        let Some((jobs, _)) = &state.open else {
            return Err("Ruvi is ending this service".to_owned());
        };
        if state.running >= MAX_SANDBOXES {
            return Err(format!("more than {MAX_SANDBOXES} sandboxes at once"));
        }
        let jobs = jobs.clone();
        state.running += 1;
        Ok((Place(self), jobs))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Nothing here can leave the state half changed.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for SandboxBroker {
    fn drop(&mut self) {
        self.close();
    }
}

impl std::fmt::Debug for SandboxBroker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let running = self.lock().running;
        f.debug_struct("SandboxBroker")
            .field("running", &running)
            .finish_non_exhaustive()
    }
}

/// One of the sandboxes that a service may have.
struct Place<'a>(&'a SandboxBroker);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.lock().running -= 1;
        self.0.ended.notify_all();
    }
}

/// Checks and starts each request, one after the other. So only one request
/// has its folders open at a time.
fn start_all(
    todo: &Receiver<Job>,
    bubblewrap: &ServiceBubblewrap,
    trampoline: &Trampoline,
    grants: &ServiceGrants,
) {
    for job in todo {
        let planned = grants.plan(&job.request).map_err(|e| e.to_string());
        let running = planned.and_then(|sandbox| {
            Running::start(bubblewrap, trampoline, &sandbox, job.files)
                .map_err(|e| format!("cannot start it: {e}"))
        });
        // Its connection waits for this.
        let _ = job.started.send(running);
    }
}

/// Which of `descriptors` is what, once each is known to be harmless.
fn standard_files(request: &SandboxRequest, descriptors: Vec<OwnedFd>) -> Result<Files, Reason> {
    let mut left = descriptors.into_iter();
    let mut files = Files::default();
    for (at, (sent, reads)) in [
        (request.stdin, true),
        (request.stdout, false),
        (request.stderr, false),
    ]
    .into_iter()
    .enumerate()
    {
        if !sent {
            continue;
        }
        let file = left.next().ok_or("an open file is missing")?;
        if !is_plain(&file, reads) {
            return Err("only pipes and plain files can be passed on".to_owned());
        }
        files[at] = Some(file);
    }
    if left.next().is_some() {
        return Err("too many open files".to_owned());
    }
    Ok(files)
}

/// Whether `file` is a pipe or a plain file, open for reading or for writing.
/// A folder would show the program what is in it, a socket or a device would
/// let it talk to something outside.
fn is_plain(file: &OwnedFd, reads: bool) -> bool {
    let (Ok(stat), Ok(flags)) = (fstat(file), fcntl_getfl(file)) else {
        return false;
    };
    let kind = FileType::from_raw_mode(stat.st_mode);
    let mode = flags & OFlags::ACCMODE;
    let other = if reads {
        OFlags::WRONLY
    } else {
        OFlags::RDONLY
    };
    matches!(kind, FileType::Fifo | FileType::RegularFile)
        && !flags.contains(OFlags::PATH)
        && mode != other
}
