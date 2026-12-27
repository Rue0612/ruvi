//! The editor's side: finds the process or starts it, and stays connected
//! while the window is open.

use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ruvi_core::plugin_env::plugin_env;

use super::place::{Place, RUNTIME_DIR_VAR, runtime_dir};
use super::{Answer, Hello, MAX_HELLO_BYTES, SERVICES_FLAG, Speaker, State};
use crate::config::XdgPaths;
use crate::service::{last_line, reap};

/// This very program, also after an update replaced its file.
const THIS_PROGRAM: &str = "/proc/self/exe";
/// The most a window waits for the process.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);
/// How often it looks again.
const POLL_EVERY: Duration = Duration::from_millis(20);
/// How long after one start it tries another, when the first found that
/// somebody else was still ending.
const START_EVERY: Duration = Duration::from_millis(500);

/// The process that manages the services of this user, for one window. Its
/// calls wait, so they belong on a worker thread. The copies of one share the
/// connection, which closes with the last of them.
#[derive(Clone, Debug)]
pub struct ServicesProcess {
    paths: XdgPaths,
    project: Option<PathBuf>,
    runtime: Option<OsString>,
    /// The program that becomes the process, and its arguments.
    launcher: Vec<OsString>,
    limit: Duration,
    connection: Arc<Mutex<Option<UnixStream>>>,
}

/// What came of one try to connect.
enum Try {
    Connected(UnixStream),
    /// Nobody listens.
    Nobody,
    /// It was ending. Another try finds out more.
    Ending,
}

impl ServicesProcess {
    /// For a window with `project` open.
    #[must_use]
    pub fn new(paths: XdgPaths, project: Option<PathBuf>) -> Self {
        Self {
            paths,
            project,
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
            tracing::warn!(target: "ruvi::plugin", "ruvi {SERVICES_FLAG}: {err}");
        }
    }

    fn connect(&self, start: bool) -> Result<(), String> {
        let connection = self.connection.lock();
        let mut connection = connection.unwrap_or_else(PoisonError::into_inner);
        if connection.as_mut().is_some_and(is_open) {
            return Ok(());
        }
        *connection = None;
        let place = Place::find(&self.paths, self.runtime.clone())?;
        let end = Instant::now() + self.limit;
        let mut child: Option<Child> = None;
        let mut next_start = Instant::now();
        let stream = loop {
            match self.try_connect(&place, end) {
                Ok(Try::Connected(stream)) => break Ok(stream),
                Ok(Try::Nobody) if !start => return Ok(()),
                Ok(Try::Nobody) => match ended(child.as_mut()) {
                    Some(false) => break Err(explain(&place, "it could not start")),
                    // The first try, or another one held the lock when it came.
                    Some(true) if Instant::now() >= next_start => {
                        child = Some(self.spawn(&place)?);
                        next_start = Instant::now() + START_EVERY;
                    }
                    Some(true) | None => {}
                },
                Ok(Try::Ending) => {}
                Err(err) => break Err(err),
            }
            if Instant::now() >= end {
                break Err(explain(&place, "it did not answer"));
            }
            std::thread::sleep(POLL_EVERY);
        };
        if let Some(child) = child {
            reap(child);
        }
        *connection = Some(stream?);
        Ok(())
    }

    fn try_connect(&self, place: &Place, end: Instant) -> Result<Try, String> {
        let mut stream = match UnixStream::connect(&place.socket) {
            Ok(stream) => stream,
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(Try::Nobody);
            }
            Err(err) => return Err(format!("cannot reach {}: {err}", place.socket.display())),
        };
        let hello = Hello {
            speaker: Speaker::this(),
            config: self.paths.config_dir.clone(),
            project: self.project.clone(),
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
            State::Ready => Ok(Try::Connected(stream)),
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
            crate::config::write_secure_file(&place.log, b"").map_err(fail)?;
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

/// Whether the process still holds the other end. It never says anything after
/// its answer.
fn is_open(stream: &mut UnixStream) -> bool {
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

/// `what`, with the last line of the log and where the log is.
fn explain(place: &Place, what: &str) -> String {
    let reason = last_line(&place.log).map_or_else(String::new, |line| format!(": {line}"));
    format!("{what}{reason} (log: {})", place.log.display())
}

#[cfg(test)]
#[path = "window_tests.rs"]
pub(crate) mod tests;
