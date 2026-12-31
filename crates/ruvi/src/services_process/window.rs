//! The editor's side: finds the process or starts it, and stays connected
//! while the window is open.

use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustix::io::{Errno, ioctl_fionbio};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType, connect, socket_with};
use ruvi_core::plugin_env::plugin_env;

use super::peer::is_same_user;
use super::place::{Place, RUNTIME_DIR_VAR, runtime_dir};
use super::program::THIS_PROGRAM;
use super::{Answer, Greeting, Hello, MAX_HELLO_BYTES, SERVICES_FLAG, Speaker, State};
use crate::config::XdgPaths;
use crate::service::explain;

/// The most a window waits for the process.
pub(super) const ANSWER_LIMIT: Duration = Duration::from_secs(10);
/// How often it looks again.
pub(super) const POLL_EVERY: Duration = Duration::from_millis(20);
/// How long after one start it tries another, when the first found that
/// somebody else was still ending.
const START_EVERY: Duration = Duration::from_millis(500);

/// The process that manages the services of this user, for one window. Its
/// calls wait, so they belong on a worker thread. The copies of one share the
/// connection, which closes with the last of them.
#[derive(Clone, Debug)]
pub struct ServicesProcess {
    pub(super) paths: XdgPaths,
    pub(super) runtime: Option<OsString>,
    /// The program that becomes the process, and its arguments.
    launcher: Vec<OsString>,
    pub(super) limit: Duration,
    connection: Arc<Mutex<Option<Connection>>>,
}

/// An open connection and who is at the other end.
#[derive(Debug)]
pub(super) struct Connection {
    pub(super) stream: UnixStream,
    process: Speaker,
}

/// Said when a process runs and this window can't find its socket.
pub(super) const OUT_OF_REACH: &str = "another Ruvi runs it where this window can't reach it, maybe with another XDG_RUNTIME_DIR: close the other windows first";

/// What came of one try to connect.
pub(super) enum Try {
    Connected(Connection),
    /// Nobody listens.
    Nobody,
    /// It was ending. Another try finds out more.
    Ending,
}

impl ServicesProcess {
    /// For one window.
    #[must_use]
    pub fn new(paths: XdgPaths) -> Self {
        Self {
            paths,
            runtime: runtime_dir(),
            launcher: vec![THIS_PROGRAM.into(), SERVICES_FLAG.into()],
            limit: ANSWER_LIMIT,
            connection: Arc::default(),
        }
    }

    /// Makes sure that the process runs and that this window is connected.
    ///
    /// # Errors
    /// Why it isn't, for the user.
    pub fn start(&self) -> Result<(), String> {
        self.connect(true)
    }

    /// Connects if the process runs, so that it stays while this window is
    /// open.
    pub fn join(&self) {
        if let Err(err) = self.connect(false) {
            log::warn!(target: "ruvi::plugin", "ruvi {SERVICES_FLAG}: {err}");
        }
    }

    fn connect(&self, start: bool) -> Result<(), String> {
        let connection = self.connection.lock();
        let mut connection = connection.unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = connection.as_ref().filter(|open| is_open(&open.stream)) {
            // An older one may give way by now.
            if !start || !Speaker::this().is_newer_than(open.process) {
                return Ok(());
            }
        }
        *connection = None;
        let place = Place::find(&self.paths, self.runtime.clone())?;
        let end = Instant::now() + self.limit;
        let mut child: Option<Child> = None;
        let mut next_start = Instant::now();
        // One that ends well found that another holds the lock.
        let mut another_runs = false;
        let found = loop {
            match self.try_connect(&place, start, end) {
                Ok(Try::Connected(found)) => break Ok(found),
                Ok(Try::Nobody) if !start => return Ok(()),
                Ok(Try::Nobody) => match ended(child.as_mut()) {
                    Some(false) => break Err(explain(&place.log, "it could not start")),
                    // The first try, or another one held the lock when it came.
                    Some(true) if Instant::now() >= next_start => {
                        another_runs = child.is_some();
                        child = Some(self.spawn(&place)?);
                        next_start = Instant::now() + START_EVERY;
                    }
                    Some(true) | None => {}
                },
                Ok(Try::Ending) => {}
                Err(err) => break Err(err),
            }
            if Instant::now() >= end {
                break Err(if another_runs {
                    OUT_OF_REACH.to_owned()
                } else {
                    explain(&place.log, "it did not answer")
                });
            }
            std::thread::sleep(POLL_EVERY);
        };
        if let Some(child) = child {
            reap(child);
        }
        *connection = Some(found?);
        Ok(())
    }

    /// Tries once to say hello. `start` offers to take the place of an older
    /// process.
    pub(super) fn try_connect(
        &self,
        place: &Place,
        start: bool,
        end: Instant,
    ) -> Result<Try, String> {
        let fail = |err: std::io::Error| format!("cannot reach {}: {err}", place.socket.display());
        let mut stream = match open_socket(&place.socket) {
            Ok(stream) => stream,
            Err(Errno::NOENT | Errno::CONNREFUSED) => return Ok(Try::Nobody),
            // Too busy to take it.
            Err(Errno::AGAIN) => return Ok(Try::Ending),
            Err(err) => return Err(fail(err.into())),
        };
        if !is_same_user(&stream) {
            return Err("its socket belongs to another user".to_owned());
        }
        // One that is just starting writes another key. It hangs up on the old
        // one, and the next try reads the new one.
        let Ok(key) = std::fs::read_to_string(&place.key) else {
            return Ok(Try::Ending);
        };
        let hello = Hello {
            greeting: Greeting {
                speaker: Speaker::this(),
                key,
                starts: start,
            },
            config: self.paths.config_dir.clone(),
        };
        let mut line = serde_json::to_vec(&hello).map_err(|err| err.to_string())?;
        line.push(b'\n');
        // At least a moment: zero would mean no limit.
        let left = end.saturating_duration_since(Instant::now());
        let limit = Some(left.max(POLL_EVERY));
        let sent = stream
            .set_read_timeout(limit)
            .and_then(|()| stream.set_write_timeout(limit))
            .and_then(|()| stream.write_all(&line));
        let mut answer = String::new();
        let mut reader = BufReader::new(&stream).take(MAX_HELLO_BYTES as u64);
        if sent.is_err() || reader.read_line(&mut answer).is_err() || answer.is_empty() {
            return Ok(Try::Ending);
        }
        let answer: Answer =
            serde_json::from_str(&answer).map_err(|err| format!("its answer is wrong: {err}"))?;
        match answer.state {
            State::Ready => Ok(Try::Connected(Connection {
                stream,
                process: answer.speaker,
            })),
            State::Retiring => Ok(Try::Ending),
            State::Incompatible => Err(format!(
                "ruvi {} still runs the services of plugins: close its windows and wait until its services end",
                answer.speaker.version_text()
            )),
            State::OtherConfig => Err(format!(
                "it runs with the config in {}, and this window has {}: close the other windows first",
                answer.config.unwrap_or_default().display(),
                self.paths.config_dir.display()
            )),
        }
    }

    fn spawn(&self, place: &Place) -> Result<Child, String> {
        let fail = |err: std::io::Error| format!("cannot start it: {err}");
        let (program, args) = self.launcher.split_first().ok_or("nothing to start")?;
        if !place.log.exists() {
            ruvi_core::persistence::write_private_transient(&place.log, b"").map_err(fail)?;
        }
        let log = std::fs::File::options().append(true).open(&place.log);
        Command::new(program)
            .args(args)
            .env_clear()
            .envs(plugin_env(
                std::env::vars_os(),
                &[RUNTIME_DIR_VAR.to_owned()],
            ))
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log.map_err(fail)?)
            .spawn()
            .map_err(fail)
    }
}

/// Connects to the socket at `path` without waiting for room in its queue.
pub(super) fn open_socket(path: &Path) -> Result<UnixStream, Errno> {
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    let socket = socket_with(AddressFamily::UNIX, SocketType::STREAM, flags, None)?;
    connect(&socket, &SocketAddrUnix::new(path)?)?;
    ioctl_fionbio(&socket, false)?;
    Ok(UnixStream::from(socket))
}

/// Whether the process still holds the other end. It never says anything after
/// its answer.
fn is_open(mut stream: &UnixStream) -> bool {
    let read = stream
        .set_nonblocking(true)
        .and_then(|()| stream.read(&mut [0]));
    matches!(read, Err(err) if err.kind() == ErrorKind::WouldBlock)
}

/// Whether `child` ended and well. `None` while it runs; without a child,
/// nothing went wrong yet.
fn ended(child: Option<&mut Child>) -> Option<bool> {
    let Some(child) = child else {
        return Some(true);
    };
    match child.try_wait() {
        Ok(status) => status.map(|status| status.success()),
        Err(_) => Some(false),
    }
}

/// Waits for `child` in the background, so that no zombie stays when it ends
/// before Ruvi.
fn reap(mut child: Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

#[cfg(test)]
#[path = "window_tests.rs"]
pub(crate) mod tests;
