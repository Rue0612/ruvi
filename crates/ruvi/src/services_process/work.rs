//! One service at work: a thread that starts it, gives it the connections of
//! the plugin's windows, answers its requests and waits until it is gone.
//!
//! The service is hostile. It gets one connection that takes the windows, for
//! as long as it lives, and nothing it says is waited for.

use std::ffi::OsString;
use std::fs::{File, Permissions};
use std::io::{self, ErrorKind, PipeReader};
use std::os::fd::AsFd as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::net::{Shutdown, shutdown};
use ruvi_core::sandbox::ServiceSockets;
use ruvi_plugin_sdk::services::{Line, Lines, ServiceEvent, ServiceRequest, Wait, send_line};
use ruvi_protocols::service_sandbox::{MAX_SANDBOXES, Running, SandboxBroker};
use ruvi_protocols::sign_in_port::SignInPorts;

use super::internet::Internet;
use super::peer::Guests;
use super::server::note;
use super::table::Slot;

const SOCKET_MODE: u32 = 0o600;
/// Connections of the service that haven't said what they are for. The oldest
/// goes first.
const MAX_SILENT: usize = 16;
/// Connections taken at once, before anything else is looked at.
const MAX_ARRIVALS: usize = 16;
/// Threads for the service's requests. More than the sandboxes it may have, so
/// that it reads why one more is refused.
const MAX_REQUESTS: usize = MAX_SANDBOXES + 16;
/// Threads for its sign-in ports. It may have one port, and reads why a second
/// is refused.
const MAX_SIGN_INS: usize = 8;
/// How long it takes no connection after the system refused one.
const PAUSE: Duration = Duration::from_millis(100);

/// How long a service may take.
#[derive(Clone, Copy, Debug)]
pub(super) struct WorkLimits {
    /// Until it takes the connections of the windows.
    pub ready: Duration,
    /// Until it is gone after it stopped taking them, or was asked to end.
    pub end: Duration,
    /// Until one of its connections says what it is for.
    pub request: Duration,
}

impl Default for WorkLimits {
    fn default() -> Self {
        Self {
            ready: Duration::from_secs(10),
            end: Duration::from_secs(90),
            request: Duration::from_secs(5),
        }
    }
}

/// Everything a service starts with.
pub(super) struct Job {
    /// Its command, which begins with bubblewrap.
    pub line: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub log: File,
    /// Their folders are there.
    pub sockets: ServiceSockets,
    pub broker: Arc<SandboxBroker>,
    pub sign_ins: Arc<SignInPorts>,
    /// Its way to its sites, if it has any.
    pub internet: Option<Internet>,
    pub slot: Slot,
    /// Closes when it has to end.
    pub ends: PipeReader,
    pub limits: WorkLimits,
}

/// Why a service never got to work.
#[derive(Debug)]
pub(super) enum Failed {
    /// Ruvi could not start or watch it.
    System(io::Error),
    /// It ended by itself.
    Ended(ExitStatus),
    /// It took too long, and Ruvi ended it.
    Silent(Duration),
    /// Somebody removes its plugin.
    Removed,
}

/// Starts the service of `job` on a thread of its own, which bubblewrap needs:
/// it ends with the thread that started it. The answer comes once the service
/// takes connections or is gone.
pub(super) fn start(job: Job) -> io::Result<Receiver<Result<(), Failed>>> {
    let (tell, told) = mpsc::channel();
    let name = format!("service-{}", job.slot.plugin());
    std::thread::Builder::new()
        .name(name)
        .spawn(move || run(job, &tell))?;
    Ok(told)
}

fn run(job: Job, tell: &Sender<Result<(), Failed>>) {
    let Job {
        line,
        env,
        log,
        sockets,
        broker,
        sign_ins,
        internet,
        slot,
        ends,
        limits,
    } = job;
    let started =
        listen(&sockets.inside).and_then(|inside| Ok((inside, Running::service(&line, env, log)?)));
    let result = match started {
        Ok((inside, running)) => {
            let work = Work {
                inside,
                own: running.namespace().map(Guests::Of),
                client: sockets.client.clone(),
                broker: Arc::clone(&broker),
                sign_ins: Arc::clone(&sign_ins),
                internet,
                slot: &slot,
                tell,
                limits,
                silent: Vec::new(),
                windows: Windows::Untaken,
                end_by: Instant::now() + limits.ready,
                asked_to_end: false,
            };
            work.run(running, &ends)
        }
        Err(err) => {
            drop(internet);
            Err(Failed::System(err))
        }
    };
    for socket in [&sockets.client, &sockets.inside] {
        let _ = std::fs::remove_file(socket);
    }
    // The next start must find nothing of this one.
    broker.close();
    sign_ins.close();
    let plugin = slot.plugin().to_owned();
    drop(slot);
    match &result {
        Ok(status) => note(&format!("{plugin}: ended, {status}")),
        Err(failed) => note(&format!("{plugin}: {failed:?}")),
    }
    // Nobody listens any more if it was ready.
    if let Err(failed) = result {
        let _ = tell.send(Err(failed));
    }
}

/// Listens at `path`, for this user alone, in place of what an earlier process
/// left there.
fn listen(path: &Path) -> io::Result<UnixListener> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, Permissions::from_mode(SOCKET_MODE))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// The connections of the plugin's windows.
#[derive(Debug)]
enum Windows {
    /// The service hasn't asked for them.
    Untaken,
    Taken {
        by: Lines,
        listener: UnixListener,
    },
    /// The service gets no more, whatever it asks.
    Closed,
}

struct Work<'a> {
    inside: UnixListener,
    /// The programs of the service. `None` when it never had one.
    own: Option<Guests>,
    /// Where the windows connect.
    client: PathBuf,
    broker: Arc<SandboxBroker>,
    sign_ins: Arc<SignInPorts>,
    /// Goes with the service, before anything that can take long.
    internet: Option<Internet>,
    slot: &'a Slot,
    tell: &'a Sender<Result<(), Failed>>,
    limits: WorkLimits,
    /// The service's connections that haven't said what they are for.
    silent: Vec<(Lines, Instant)>,
    windows: Windows,
    /// When Ruvi ends it, unless it takes the connections and keeps them.
    end_by: Instant,
    asked_to_end: bool,
}

/// What a wait found.
struct Woken {
    ended: bool,
    asked_to_end: bool,
    inside: bool,
    taker: bool,
    window: bool,
    silent: Vec<bool>,
}

impl Work<'_> {
    /// Serves until every process of the service is gone.
    fn run(mut self, running: Running, ends: &PipeReader) -> Result<ExitStatus, Failed> {
        loop {
            let woken = match self.wait(&running, ends) {
                Ok(woken) => woken,
                Err(err) => {
                    self.internet = None;
                    self.slot.ending();
                    let _ = running.finish(true);
                    return Err(Failed::System(err));
                }
            };
            let was_ready = !matches!(self.windows, Windows::Untaken);
            if woken.ended {
                self.internet = None;
                // Before the wait for all that it leaves.
                self.slot.ending();
                // Its connections close only now: nothing connects to a
                // service that is gone.
                self.windows = Windows::Closed;
                let status = running.finish(false).map_err(Failed::System)?;
                return if was_ready {
                    Ok(status)
                } else {
                    Err(Failed::Ended(status))
                };
            }
            if self.is_late() {
                self.internet = None;
                self.slot.ending();
                let status = running.finish(true).map_err(Failed::System)?;
                return if was_ready {
                    Ok(status)
                } else if self.asked_to_end {
                    Err(Failed::Removed)
                } else {
                    Err(Failed::Silent(self.limits.ready))
                };
            }
            if woken.asked_to_end {
                self.asked_to_end = true;
                if was_ready {
                    self.close_windows();
                } else {
                    self.end_by = Instant::now();
                }
            }
            if woken.taker {
                // It says nothing after its first line, so it closed.
                self.close_windows();
            }
            if woken.window {
                self.welcome_windows();
            }
            self.hear(&woken.silent);
            if woken.inside {
                self.welcome_service();
            }
        }
    }

    /// Whether its time is over. A service that takes connections has no limit.
    fn is_late(&self) -> bool {
        !matches!(self.windows, Windows::Taken { .. }) && Instant::now() >= self.end_by
    }

    fn wait(&self, running: &Running, ends: &PipeReader) -> io::Result<Woken> {
        let limit = (!matches!(self.windows, Windows::Taken { .. })).then_some(self.end_by);
        let next = self
            .silent
            .iter()
            .map(|(_, until)| *until)
            .chain(limit)
            .min();
        let left = next.map(|at| at.saturating_duration_since(Instant::now()));
        let left = left.and_then(|left| Timespec::try_from(left).ok());

        // An end that was seen stays readable for ever.
        let ends_flags = if self.asked_to_end {
            None
        } else {
            Some(PollFd::new(ends, PollFlags::IN))
        };
        let mut fds = vec![
            PollFd::from_borrowed_fd(running.ended(), PollFlags::IN),
            PollFd::new(&self.inside, PollFlags::IN),
        ];
        fds.extend(
            self.silent
                .iter()
                .map(|(lines, _)| PollFd::new(lines.stream(), PollFlags::IN)),
        );
        let silent_end = fds.len();
        if let Windows::Taken { by, listener } = &self.windows {
            fds.push(PollFd::new(by.stream(), PollFlags::IN));
            fds.push(PollFd::new(listener, PollFlags::IN));
        }
        let taken_end = fds.len();
        fds.extend(ends_flags);
        match poll(&mut fds, left.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(err) => return Err(err.into()),
        }
        let happened: Vec<bool> = fds.iter().map(|fd| !fd.revents().is_empty()).collect();
        let taken = &happened[silent_end..taken_end];
        Ok(Woken {
            ended: happened[0],
            inside: happened[1],
            silent: happened[2..silent_end].to_vec(),
            taker: taken.first().copied().unwrap_or_default(),
            window: taken.get(1).copied().unwrap_or_default(),
            asked_to_end: happened.get(taken_end).copied().unwrap_or_default(),
        })
    }

    /// Takes the service's own connections.
    fn welcome_service(&mut self) {
        let until = Instant::now() + self.limits.request;
        for stream in arrivals(&self.inside, self.own) {
            self.silent.push((Lines::new(stream), until));
        }
        let too_many = self.silent.len().saturating_sub(MAX_SILENT);
        self.silent.drain(..too_many);
    }

    /// Reads what the service's connections are for.
    fn hear(&mut self, ready: &[bool]) {
        let ready = ready.iter().copied().chain(std::iter::repeat(false));
        for ((mut lines, until), ready) in std::mem::take(&mut self.silent).into_iter().zip(ready) {
            let line = if ready {
                lines.next(Wait::Now)
            } else {
                Err(ErrorKind::WouldBlock.into())
            };
            match line {
                Ok(Some(line)) => self.serve(lines, line),
                Err(err) if err.kind() == ErrorKind::WouldBlock && Instant::now() < until => {
                    self.silent.push((lines, until));
                }
                // Closed, broken or too slow.
                Ok(None) | Err(_) => {}
            }
        }
    }

    /// Does what the first `line` of a connection asks. Anything unknown
    /// closes it.
    fn serve(&mut self, lines: Lines, line: Line) {
        match serde_json::from_slice(&line.text) {
            Ok(ServiceRequest::Run(request)) => {
                // Each of these threads has the broker, and so has this one.
                if Arc::strong_count(&self.broker) > MAX_REQUESTS {
                    return;
                }
                let broker = Arc::clone(&self.broker);
                let thread = std::thread::Builder::new().name("service-sandbox".to_owned());
                // Without a thread the connection closes, which says no too.
                let _ = thread.spawn(move || broker.serve(&lines, request, line.descriptors));
            }
            Ok(ServiceRequest::SignIn(asked)) if line.descriptors.is_empty() => {
                if Arc::strong_count(&self.sign_ins) > MAX_SIGN_INS {
                    return;
                }
                let ports = Arc::clone(&self.sign_ins);
                let thread = std::thread::Builder::new().name("service-sign-in".to_owned());
                let _ = thread.spawn(move || ports.serve(&lines, &asked));
            }
            Ok(ServiceRequest::TakeConnections) if line.descriptors.is_empty() => self.take(lines),
            _ => {}
        }
    }

    /// Gives the windows to the connection of `by`, the first time only: after
    /// that, a program that the service runs could ask in its place.
    fn take(&mut self, by: Lines) {
        if !matches!(self.windows, Windows::Untaken) || self.asked_to_end {
            return;
        }
        match listen(&self.client).and_then(|l| by.stream().set_nonblocking(true).map(|()| l)) {
            Ok(listener) => {
                self.windows = Windows::Taken { by, listener };
                self.slot.ready();
                let _ = self.tell.send(Ok(()));
            }
            Err(err) => {
                note(&format!(
                    "cannot listen at {}: {err}",
                    self.client.display()
                ));
                self.end_by = Instant::now();
            }
        }
    }

    /// Hands the windows that connected to the service.
    fn welcome_windows(&mut self) {
        let Windows::Taken { by, listener } = &self.windows else {
            return;
        };
        let handed = arrivals(listener, Some(Guests::Sandboxed))
            .into_iter()
            .try_for_each(|window| hand_over(by, &window));
        if handed.is_err() {
            self.close_windows();
        }
    }

    /// No window connects from here on. The service still gets those that did,
    /// and then reads the end of its connection.
    fn close_windows(&mut self) {
        let Windows::Taken { by, listener } = std::mem::replace(&mut self.windows, Windows::Closed)
        else {
            return;
        };
        self.end_by = Instant::now() + self.limits.end;
        // Before the last ones are taken: whoever connects later must find
        // nobody, and start the service again.
        self.slot.ending();
        let _ = std::fs::remove_file(&self.client);
        for window in last_arrivals(&listener, Guests::Sandboxed) {
            if hand_over(&by, &window).is_err() {
                break;
            }
        }
    }
}

/// Gives `window` to the service. One that a slow service has no room for is
/// closed.
///
/// # Errors
/// When the service doesn't listen any more.
fn hand_over(by: &Lines, window: &UnixStream) -> io::Result<()> {
    match send_line(by.stream(), &ServiceEvent::Connection, &[window.as_fd()]) {
        Err(err) if err.kind() == ErrorKind::WouldBlock => Ok(()),
        done => done,
    }
}

/// The connections of `guests` that wait at `listener`, and nobody else can
/// connect from here on: whoever has a deleted socket open could go on for ever.
fn last_arrivals(listener: &UnixListener, guests: Guests) -> Vec<UnixStream> {
    if let Err(err) = shutdown(listener, Shutdown::Read) {
        note(&format!("cannot close a socket: {err}"));
        return Vec::new();
    }
    let accepted = std::iter::from_fn(|| listener.accept().ok());
    accepted
        .map(|(stream, _)| stream)
        .filter(|stream| guests.has(stream))
        .collect()
}

/// The connections of `guests` among the next that wait at `listener`. All
/// others are closed, and count too: a crowd must not keep this thread here.
fn arrivals(listener: &UnixListener, guests: Option<Guests>) -> Vec<UnixStream> {
    let mut arrived = Vec::new();
    for _ in 0..MAX_ARRIVALS {
        match listener.accept() {
            Ok((stream, _)) => {
                if guests.is_some_and(|guests| guests.has(&stream)) {
                    arrived.push(stream);
                }
            }
            Err(err) => {
                // Without this pause it would be asked again at once.
                if !matches!(
                    err.kind(),
                    ErrorKind::WouldBlock | ErrorKind::ConnectionAborted
                ) {
                    note(&format!("cannot take a connection: {err}"));
                    std::thread::sleep(PAUSE);
                }
                break;
            }
        }
    }
    arrived
}

#[cfg(test)]
#[path = "work_tests.rs"]
mod tests;
