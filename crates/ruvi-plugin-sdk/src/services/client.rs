//! The service's side of a sandbox.

use std::io::{self, ErrorKind};
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use super::{Lines, SandboxAnswer, SandboxRequest, ServiceRequest, Wait, send_line};

/// How long Ruvi may take to say whether it starts a sandbox.
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// Why Ruvi didn't do what the service asked for.
#[derive(Debug)]
pub enum StartError {
    /// Ruvi refused, with its reason.
    Refused(String),
    /// Ruvi could not be asked, or didn't answer.
    Io(io::Error),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(reason) => write!(f, "Ruvi refused: {reason}"),
            Self::Io(error) => write!(f, "cannot ask Ruvi: {error}"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<io::Error> for StartError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Why there is no exit code.
#[derive(Debug)]
pub enum WaitError {
    /// The program never ran, with the reason. Nothing it would have said or
    /// done means anything.
    NotStarted(String),
    /// Ruvi went away, and the sandbox with it. [`Sandbox::try_wait`] and
    /// [`Sandbox::wait`] can't tell how the program ended.
    Io(io::Error),
}

impl std::fmt::Display for WaitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotStarted(reason) => write!(f, "the program did not start: {reason}"),
            Self::Io(error) => write!(f, "cannot tell how the program ended: {error}"),
        }
    }
}

impl std::error::Error for WaitError {}

/// Tells Ruvi that the service is at work, until it is dropped. Keep one while
/// there is work: a newer one replaces the one before it.
#[derive(Debug)]
pub struct AtWork {
    _open: UnixStream,
}

impl AtWork {
    /// Says so over the service's `socket`.
    ///
    /// # Errors
    /// When Ruvi can't be reached.
    pub fn start(socket: &Path) -> io::Result<Self> {
        let open = UnixStream::connect(socket)?;
        send_line(&open, &ServiceRequest::Work {}, &[])?;
        Ok(Self { _open: open })
    }
}

/// The standard input, output and error of the program, each a pipe or a
/// plain file. A missing one is `/dev/null`.
#[derive(Debug, Default)]
pub struct Files {
    /// Standard input.
    pub stdin: Option<OwnedFd>,
    /// Standard output.
    pub stdout: Option<OwnedFd>,
    /// Standard error.
    pub stderr: Option<OwnedFd>,
}

/// A running sandbox, made by Ruvi. Dropping it ends everything in it.
#[derive(Debug)]
pub struct Sandbox {
    lines: Lines,
    /// Its exit code, or why it never ran.
    end: Option<Result<i32, String>>,
}

impl Sandbox {
    /// Asks Ruvi, over the service's `socket`, to run `request`. Which of
    /// `files` are there is filled in.
    ///
    /// # Errors
    /// [`StartError::Refused`] when the request asks for more than the
    /// service has.
    pub fn start(
        socket: &Path,
        request: SandboxRequest,
        files: &Files,
    ) -> Result<Self, StartError> {
        Self::start_over(UnixStream::connect(socket)?, request, files)
    }

    fn start_over(
        stream: UnixStream,
        mut request: SandboxRequest,
        files: &Files,
    ) -> Result<Self, StartError> {
        request.stdin = files.stdin.is_some();
        request.stdout = files.stdout.is_some();
        request.stderr = files.stderr.is_some();
        let sent: Vec<_> = [&files.stdin, &files.stdout, &files.stderr]
            .into_iter()
            .flatten()
            .map(AsFd::as_fd)
            .collect();
        send_line(&stream, &ServiceRequest::Run(Box::new(request)), &sent)?;
        let mut lines = Lines::new(stream);
        match answer(&mut lines, Wait::Until(Instant::now() + START_TIMEOUT))? {
            SandboxAnswer::Started {} => Ok(Self { lines, end: None }),
            SandboxAnswer::Refused { reason } => Err(StartError::Refused(reason)),
            SandboxAnswer::Ended { .. } | SandboxAnswer::Failed { .. } => {
                Err(StartError::Io(ErrorKind::InvalidData.into()))
            }
        }
    }

    /// Waits until every process in it ended, and returns the program's exit
    /// code, or 128 plus the signal that ended it.
    ///
    /// # Errors
    /// [`WaitError::NotStarted`] when the program never ran.
    pub fn wait(&mut self) -> Result<i32, WaitError> {
        self.ended(Wait::Forever)
    }

    /// Like [`Self::wait`], but `None` when it still runs.
    ///
    /// # Errors
    /// As [`Self::wait`].
    pub fn try_wait(&mut self) -> Result<Option<i32>, WaitError> {
        match self.ended(Wait::Now) {
            Err(WaitError::Io(error)) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            other => other.map(Some),
        }
    }

    /// Ends everything in it. [`Self::wait`] says when that is done.
    ///
    /// # Errors
    /// When Ruvi went away. The sandbox ended then too.
    pub fn kill(&self) -> io::Result<()> {
        self.lines.stream().shutdown(Shutdown::Write)
    }

    fn ended(&mut self, wait: Wait) -> Result<i32, WaitError> {
        let end = match self.end.take() {
            Some(end) => end,
            None => match answer(&mut self.lines, wait).map_err(WaitError::Io)? {
                SandboxAnswer::Ended { code } => Ok(code),
                SandboxAnswer::Failed { reason } => Err(reason),
                _ => return Err(WaitError::Io(ErrorKind::InvalidData.into())),
            },
        };
        self.end.insert(end).clone().map_err(WaitError::NotStarted)
    }
}

fn answer(lines: &mut Lines, wait: Wait) -> io::Result<SandboxAnswer> {
    let line = lines.next(wait)?.ok_or(ErrorKind::UnexpectedEof)?;
    Ok(serde_json::from_slice(&line.text)?)
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
