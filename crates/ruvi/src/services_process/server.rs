//! The process itself: one thread that waits for its socket and its windows.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::net::sockopt::socket_peercred;
use rustix::process::{geteuid, setsid};

use super::place::{Place, runtime_dir};
use super::{Answer, Hello, MAX_HELLO_BYTES, Speaker, State};
use crate::config::{XdgPaths, write_secure_file};

/// Its name in a list of processes.
const PROCESS_NAME: &str = "ruvi-services";
/// Where the system takes that name from.
const NAME_FILE: &str = "/proc/self/comm";
const SOCKET_MODE: u32 = 0o600;
/// The most connections at once. A window has one.
const MAX_GUESTS: usize = 256;
const READ_BYTES: usize = 4 * 1024;
/// How long to wait after the system refused a connection, which it may do
/// again at once.
const PAUSE: Duration = Duration::from_millis(100);

/// How long it waits for others.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// Until a guest has said hello.
    hello: Duration,
    /// Until the first window, or it ends.
    first_window: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hello: Duration::from_secs(5),
            first_window: Duration::from_secs(10),
        }
    }
}

/// Runs until nobody needs it. Does nothing when another one already runs.
///
/// # Errors
/// Why it can't run.
pub(super) fn run() -> Result<(), String> {
    // The terminal and the project of the window must not hold it, nor it them.
    setsid().map_err(|err| format!("cannot leave the terminal: {err}"))?;
    std::env::set_current_dir("/").map_err(|err| err.to_string())?;
    // Only a name: a system without the file changes nothing else.
    let _ = std::fs::write(NAME_FILE, PROCESS_NAME);

    let paths = XdgPaths::resolve().map_err(|err| err.to_string())?;
    run_at(&paths, runtime_dir(), Limits::default())
}

fn run_at(paths: &XdgPaths, runtime: Option<OsString>, limits: Limits) -> Result<(), String> {
    let place = &Place::find(paths, runtime)?;
    let config = paths.config_dir.clone();
    let Some(_lock) = place.lock()? else {
        return Ok(());
    };
    write_secure_file(&place.log, b"")
        .map_err(|err| format!("cannot write {}: {err}", place.log.display()))?;
    let version = Speaker::this().version_text();
    eprintln!("started: ruvi {version}, process {}", std::process::id());
    let end = Server::new(listen(place)?, config, limits).serve()?;
    eprintln!("{end}");
    Ok(())
}

/// Listens on the socket of `place`. Only the holder of the lock may: it
/// replaces the socket that a process before it left behind.
fn listen(place: &Place) -> Result<UnixListener, String> {
    let fail = |err: std::io::Error| format!("cannot listen on {}: {err}", place.socket.display());
    match std::fs::remove_file(&place.socket) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(fail(err)),
        _ => {}
    }
    let listener = UnixListener::bind(&place.socket).map_err(fail)?;
    let private = std::fs::Permissions::from_mode(SOCKET_MODE);
    std::fs::set_permissions(&place.socket, private).map_err(fail)?;
    listener.set_nonblocking(true).map_err(fail)?;
    Ok(listener)
}

/// A connection: a window once it said hello.
#[derive(Debug)]
struct Guest {
    stream: UnixStream,
    since: Instant,
    /// What it said before the end of its line.
    said: Vec<u8>,
    is_window: bool,
}

/// What the process holds.
#[derive(Debug)]
struct Server {
    listener: UnixListener,
    /// The config directory.
    config: PathBuf,
    limits: Limits,
    started: Instant,
    guests: Vec<Guest>,
    had_window: bool,
    /// The services at work, each by plugin and project.
    at_work: BTreeSet<(String, PathBuf)>,
}

impl Server {
    fn new(listener: UnixListener, config: PathBuf, limits: Limits) -> Self {
        Self {
            listener,
            config,
            limits,
            started: Instant::now(),
            guests: Vec::new(),
            had_window: false,
            at_work: BTreeSet::new(),
        }
    }

    /// Serves until nothing needs it, and says why it ended.
    fn serve(mut self) -> Result<String, String> {
        loop {
            if let Some(end) = self.step()? {
                return Ok(end);
            }
        }
    }

    /// Waits for the next thing that happens and acts on it. Returns why the
    /// process has to end, once it does.
    fn step(&mut self) -> Result<Option<String>, String> {
        let (arrival, mut ready) = self.wait()?;
        if arrival {
            self.welcome();
            ready.resize(self.guests.len(), false);
        }
        let mut kept = Vec::with_capacity(self.guests.len());
        for (mut guest, ready) in std::mem::take(&mut self.guests).into_iter().zip(ready) {
            if ready {
                match self.hear(&mut guest) {
                    Heard::Retire(newer) => return Ok(Some(format!("gives way to ruvi {newer}"))),
                    Heard::HangUp => continue,
                    Heard::Keep => {}
                }
            }
            if guest.is_window || guest.since.elapsed() < self.limits.hello {
                kept.push(guest);
            }
        }
        self.guests = kept;
        Ok(self.is_done().then(|| "ends: nobody needs it".to_owned()))
    }

    fn is_done(&self) -> bool {
        let waits = !self.had_window && self.started.elapsed() < self.limits.first_window;
        !waits && self.at_work.is_empty() && !self.guests.iter().any(|guest| guest.is_window)
    }

    /// Whether somebody wants to connect, and which guests have something to
    /// say. Also returns when the next limit is reached.
    fn wait(&self) -> Result<(bool, Vec<bool>), String> {
        let silent = self.guests.iter().filter(|guest| !guest.is_window);
        let hello = silent.map(|guest| guest.since + self.limits.hello);
        let first = (!self.had_window).then(|| self.started + self.limits.first_window);
        let next = hello.chain(first).min();
        let left = next.map(|at| at.saturating_duration_since(Instant::now()));
        let left = left.and_then(|left| Timespec::try_from(left).ok());

        let mut fds = vec![PollFd::new(&self.listener, PollFlags::IN)];
        let guests = self.guests.iter();
        fds.extend(guests.map(|guest| PollFd::new(&guest.stream, PollFlags::IN)));
        match poll(&mut fds, left.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(err) => return Err(format!("cannot wait for its windows: {err}")),
        }
        let mut happened = fds.iter().map(|fd| !fd.revents().is_empty());
        let arrival = happened.next().unwrap_or_default();
        Ok((arrival, happened.collect()))
    }

    /// Takes the connections that wait, those of this user only.
    fn welcome(&mut self) {
        loop {
            let stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(err) if err.kind() == ErrorKind::WouldBlock => return,
                Err(err) => {
                    eprintln!("cannot take a connection: {err}");
                    std::thread::sleep(PAUSE);
                    return;
                }
            };
            let same_user = socket_peercred(&stream).is_ok_and(|peer| peer.uid == geteuid());
            if same_user && self.guests.len() < MAX_GUESTS && stream.set_nonblocking(true).is_ok() {
                self.guests.push(Guest {
                    stream,
                    since: Instant::now(),
                    said: Vec::new(),
                    is_window: false,
                });
            }
        }
    }

    /// Reads what `guest` says and answers its hello.
    fn hear(&mut self, guest: &mut Guest) -> Heard {
        let mut bytes = [0; READ_BYTES];
        loop {
            match guest.stream.read(&mut bytes) {
                Ok(0) => return Heard::HangUp,
                // No window has anything to ask yet.
                Ok(_) if guest.is_window => return Heard::HangUp,
                Ok(count) => guest.said.extend_from_slice(&bytes[..count]),
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return Heard::HangUp,
            }
            if guest.said.len() > MAX_HELLO_BYTES {
                return Heard::HangUp;
            }
        }
        let Some(end) = guest.said.iter().position(|byte| *byte == b'\n') else {
            return Heard::Keep;
        };
        let said = std::mem::take(&mut guest.said);
        let (line, rest) = said.split_at(end);
        if rest.len() > 1 {
            return Heard::HangUp;
        }
        let Some((speaker, state)) = self.consider(line) else {
            return Heard::HangUp;
        };
        let told = self.tell(&mut guest.stream, state);
        match state {
            State::Retiring => Heard::Retire(speaker.version_text()),
            State::Ready if told => {
                guest.is_window = true;
                self.had_window = true;
                Heard::Keep
            }
            _ => Heard::HangUp,
        }
    }

    /// What to answer to `line`. `None` when it is no hello.
    fn consider(&self, line: &[u8]) -> Option<(Speaker, State)> {
        let this = Speaker::this();
        // First only what every protocol has.
        let speaker: Speaker = serde_json::from_slice(line).ok()?;
        let state = if speaker.is_newer_than(this) && self.at_work.is_empty() {
            State::Retiring
        } else if speaker.protocol != this.protocol {
            State::Incompatible
        } else {
            let hello: Hello = serde_json::from_slice(line).ok()?;
            // Only the text: a folder on a network can hang, and this thread
            // serves every window.
            let mut dirs = hello.project.iter().chain([&hello.config]);
            if !dirs.all(|dir| dir.is_absolute()) {
                return None;
            }
            if hello.config == self.config {
                State::Ready
            } else {
                State::OtherConfig
            }
        };
        Some((speaker, state))
    }

    /// Answers a hello. A guest that doesn't take one short line is gone.
    fn tell(&self, stream: &mut UnixStream, state: State) -> bool {
        let answer = Answer {
            speaker: Speaker::this(),
            state,
            config: (state == State::OtherConfig).then(|| self.config.clone()),
        };
        let Ok(mut line) = serde_json::to_vec(&answer) else {
            return false;
        };
        line.push(b'\n');
        stream.write_all(&line).is_ok()
    }
}

/// What to do with a guest after hearing it.
#[derive(Debug)]
enum Heard {
    Keep,
    HangUp,
    /// End, for the Ruvi of this version.
    Retire(String),
}

#[cfg(test)]
#[path = "server_tests.rs"]
pub(super) mod tests;
