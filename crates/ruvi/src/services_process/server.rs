//! The process itself: one thread that waits for its socket and its windows.
//! Requests and services have threads of their own (`answer`, `work`).

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, PipeReader, Read as _, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit, setsid};
use ruvi_core::persistence::write_private_transient;

use super::answer::Answers;
use super::peer::is_same_user;
use super::place::{Place, runtime_dir};
use super::program::OwnCopy;
use super::request::{MAX_LINE_BYTES, Request};
use super::table::Table;
use super::tray;
use super::work::WorkLimits;
use super::{Answer, Greeting, Hello, MAX_HELLO_BYTES, Speaker, State};
use crate::config::{RuviConfig, XdgPaths};
use crate::sandbox_exec::open_files::close_open_files;

/// Its name in a list of processes.
const PROCESS_NAME: &str = "ruvi-services";
/// Where the system takes that name from.
const NAME_FILE: &str = "/proc/self/comm";
const SOCKET_MODE: u32 = 0o600;
/// The most windows at once.
const MAX_WINDOWS: usize = 256;
/// The most connections that haven't said hello. The oldest one goes first.
const MAX_SILENT: usize = 32;
/// The most connections it takes before it hears those it has.
const MAX_ARRIVALS: usize = 16;
const READ_BYTES: usize = 4 * 1024;
/// How long it takes no connection after the system refused one, which it may
/// do again at once.
const PAUSE: Duration = Duration::from_millis(100);
/// Where the system gives random bytes.
const RANDOM_FILE: &str = "/dev/urandom";
const KEY_BYTES: usize = 32;

/// How long it waits for others.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// Until a guest has said hello.
    hello: Duration,
    /// Until the first window, or it ends.
    first_window: Duration,
    work: WorkLimits,
    /// Whether it shows an icon in the system's tray.
    tray: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hello: Duration::from_secs(5),
            first_window: Duration::from_secs(10),
            work: WorkLimits::default(),
            tray: false,
        }
    }
}

/// Runs until nobody needs it. Does nothing when another one already runs.
///
/// # Errors
/// Why it can't run.
pub(super) fn run() -> Result<(), String> {
    // First of all: later it would close the files that this process opens.
    close_open_files()?;
    // The terminal and the project of the window must not hold it, nor it them.
    setsid().map_err(|err| format!("cannot leave the terminal: {err}"))?;
    std::env::set_current_dir("/").map_err(|err| err.to_string())?;
    // Only a name: a system without the file changes nothing else.
    let _ = std::fs::write(NAME_FILE, PROCESS_NAME);

    let paths = XdgPaths::resolve().map_err(|err| err.to_string())?;
    let (config, _) = RuviConfig::load_from_path(&paths.config_file());
    let limits = Limits {
        tray: config.tray_icon,
        ..Limits::default()
    };
    run_at(&paths, runtime_dir(), limits)
}

fn run_at(paths: &XdgPaths, runtime: Option<OsString>, limits: Limits) -> Result<(), String> {
    let place = &Place::find(paths, runtime)?;
    let Some(_lock) = place.lock()? else {
        return Ok(());
    };
    // Truncate in place instead of atomic rename: `window.rs` already attached
    // this file's open inode as `stderr`, so replacing it would unlink `stderr`
    // and drop subsequent `note` output.
    truncate_private_log(&place.log)
        .map_err(|err| format!("cannot write {}: {err}", place.log.display()))?;
    let version = Speaker::this().version_text();
    note(&format!(
        "started: ruvi {version}, process {}",
        std::process::id()
    ));
    raise_file_limit();
    let copy = OwnCopy::make(paths).map_err(|err| format!("cannot copy Ruvi's program: {err}"))?;
    let (table, woken) = Table::new().map_err(|err| err.to_string())?;
    if limits.tray {
        tray::show(Arc::clone(&table));
    }
    let answers = Arc::new(Answers {
        paths: paths.clone(),
        sockets: place.services.clone(),
        program: copy.path(),
        table,
        limits: limits.work,
    });
    let key = new_key(place)?;
    let end = Server::new(listen(place)?, key, answers, woken, limits).serve()?;
    note(&end);
    Ok(())
}

/// Each sandbox has a few open files here, and the usual limit is low.
fn raise_file_limit() {
    let limit = getrlimit(Resource::Nofile);
    let most = Rlimit {
        current: limit.maximum,
        ..limit
    };
    if let Err(err) = setrlimit(Resource::Nofile, most) {
        note(&format!("cannot open more files at once: {err}"));
    }
}

/// Truncates `path` in place with `0o600` permissions while preserving its inode.
fn truncate_private_log(path: &Path) -> io::Result<()> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(())
}

/// Writes a line to the log. A full disk must not end the process, as
/// `eprintln!` would.
pub(super) fn note(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Makes the key of this process and writes it for the windows.
fn new_key(place: &Place) -> Result<String, String> {
    let mut bytes = [0; KEY_BYTES];
    File::open(RANDOM_FILE)
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|err| format!("cannot read {RANDOM_FILE}: {err}"))?;
    let key = bytes.iter().fold(String::new(), |mut key, byte| {
        let _ = write!(key, "{byte:02x}");
        key
    });
    write_private_transient(&place.key, key.as_bytes())
        .map_err(|err| format!("cannot write {}: {err}", place.key.display()))?;
    Ok(key)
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
    /// Until when it takes no connection, after the system refused one.
    paused_until: Option<Instant>,
    key: String,
    /// What the services are at, and who answers the windows.
    answers: Arc<Answers>,
    /// Readable when that changed.
    woken: PipeReader,
    limits: Limits,
    started: Instant,
    guests: Vec<Guest>,
    had_window: bool,
}

impl Server {
    fn new(
        listener: UnixListener,
        key: String,
        answers: Arc<Answers>,
        woken: PipeReader,
        limits: Limits,
    ) -> Self {
        Self {
            listener,
            paused_until: None,
            key,
            answers,
            woken,
            limits,
            started: Instant::now(),
            guests: Vec::new(),
            had_window: false,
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
                    Heard::Request(request) => {
                        if let Err(err) = self.answers.spawn(guest.stream, *request) {
                            note(&format!("cannot answer a window: {err}"));
                        }
                        continue;
                    }
                    Heard::Keep => {}
                }
            }
            if guest.is_window || guest.since.elapsed() < self.limits.hello {
                kept.push(guest);
            }
        }
        // The guests are in the order they came.
        let silent = kept.iter().filter(|guest| !guest.is_window).count();
        let mut too_many = silent.saturating_sub(MAX_SILENT);
        kept.retain(|guest| {
            let goes = !guest.is_window && too_many > 0;
            too_many -= usize::from(goes);
            !goes
        });
        self.guests = kept;
        Ok(self.is_done().then(|| "ends: nobody needs it".to_owned()))
    }

    fn windows(&self) -> usize {
        self.guests.iter().filter(|guest| guest.is_window).count()
    }

    fn is_done(&self) -> bool {
        if self.answers.table.has_quit() {
            return true;
        }
        let waits = !self.had_window && self.started.elapsed() < self.limits.first_window;
        !waits && self.answers.table.is_idle() && self.windows() == 0
    }

    /// Whether somebody wants to connect, and which guests have something to
    /// say. Also returns when the next limit is reached.
    fn wait(&self) -> Result<(bool, Vec<bool>), String> {
        let silent = self.guests.iter().filter(|guest| !guest.is_window);
        let hello = silent.map(|guest| guest.since + self.limits.hello);
        let first = (!self.had_window).then(|| self.started + self.limits.first_window);
        let next = hello.chain(first).chain(self.paused_until).min();
        let left = next.map(|at| at.saturating_duration_since(Instant::now()));
        let left = left.and_then(|left| Timespec::try_from(left).ok());

        let arrivals = if self
            .paused_until
            .is_some_and(|until| Instant::now() < until)
        {
            PollFlags::empty()
        } else {
            PollFlags::IN
        };
        let mut fds = vec![
            PollFd::new(&self.woken, PollFlags::IN),
            PollFd::new(&self.listener, arrivals),
        ];
        let guests = self.guests.iter();
        fds.extend(guests.map(|guest| PollFd::new(&guest.stream, PollFlags::IN)));
        match poll(&mut fds, left.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(err) => return Err(format!("cannot wait for its windows: {err}")),
        }
        let mut happened = fds.iter().map(|fd| !fd.revents().is_empty());
        if happened.next().unwrap_or_default() {
            // It never waits, and what is left wakes the next turn.
            let _ = (&self.woken).read(&mut [0; READ_BYTES]);
        }
        let arrival = happened.next().unwrap_or_default();
        Ok((arrival, happened.collect()))
    }

    /// Takes connections that wait, those of this user only.
    fn welcome(&mut self) {
        for _ in 0..MAX_ARRIVALS {
            let stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(err) if err.kind() == ErrorKind::WouldBlock => return,
                Err(err) => {
                    // Said once, however long it lasts.
                    if self.paused_until.is_none() {
                        note(&format!("cannot take a connection: {err}"));
                    }
                    self.paused_until = Some(Instant::now() + PAUSE);
                    return;
                }
            };
            self.paused_until = None;
            if is_same_user(&stream) && stream.set_nonblocking(true).is_ok() {
                self.guests.push(Guest {
                    stream,
                    since: Instant::now(),
                    said: Vec::new(),
                    is_window: false,
                });
            }
        }
    }

    /// Reads what `guest` says: its hello, and then a request at most.
    fn hear(&mut self, guest: &mut Guest) -> Heard {
        let mut bytes = [0; READ_BYTES];
        loop {
            match guest.stream.read(&mut bytes) {
                Ok(0) => return Heard::HangUp,
                Ok(count) => guest.said.extend_from_slice(&bytes[..count]),
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return Heard::HangUp,
            }
            let most = if guest.is_window {
                MAX_LINE_BYTES
            } else {
                MAX_HELLO_BYTES
            };
            if guest.said.len() > most {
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
        if guest.is_window {
            return match serde_json::from_slice(line) {
                Ok(request) => Heard::Request(Box::new(request)),
                Err(_) => Heard::HangUp,
            };
        }
        let Some((speaker, state)) = self.consider(line) else {
            return Heard::HangUp;
        };
        let told = self.tell(&mut guest.stream, state);
        match state {
            State::Retiring => Heard::Retire(speaker.version_text()),
            State::Ready if told && self.windows() < MAX_WINDOWS => {
                guest.is_window = true;
                self.had_window = true;
                Heard::Keep
            }
            _ => Heard::HangUp,
        }
    }

    /// What to answer to `line`. `None` when it is no hello of a window.
    fn consider(&self, line: &[u8]) -> Option<(Speaker, State)> {
        let this = Speaker::this();
        // First only what every protocol has.
        let greeting: Greeting = serde_json::from_slice(line).ok()?;
        if greeting.key != self.key {
            return None;
        }
        let speaker = greeting.speaker;
        if speaker.protocol == this.protocol {
            let hello: Hello = serde_json::from_slice(line).ok()?;
            if !hello.config.is_absolute() {
                return None;
            }
            if hello.config != self.answers.paths.config_dir {
                return Some((speaker, State::OtherConfig));
            }
        }
        let is_idle = self.answers.table.is_idle();
        let gives_way = greeting.starts && speaker.is_newer_than(this) && is_idle;
        let state = if gives_way {
            State::Retiring
        } else if speaker.protocol == this.protocol {
            State::Ready
        } else {
            State::Incompatible
        };
        Some((speaker, state))
    }

    /// Answers a hello. A guest that doesn't take one short line is gone.
    fn tell(&self, stream: &mut UnixStream, state: State) -> bool {
        let answer = Answer {
            speaker: Speaker::this(),
            state,
            config: (state == State::OtherConfig).then(|| self.answers.paths.config_dir.clone()),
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
    /// Answer this, on the connection it came from.
    Request(Box<Request>),
    /// End, for the Ruvi of this version.
    Retire(String),
}

#[cfg(test)]
#[path = "server_tests.rs"]
pub(super) mod tests;
