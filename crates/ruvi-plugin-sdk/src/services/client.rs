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

/// Why there is no sandbox.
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
            Self::Refused(reason) => write!(f, "Ruvi refused the sandbox: {reason}"),
            Self::Io(error) => write!(f, "cannot ask Ruvi for a sandbox: {error}"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<io::Error> for StartError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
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
    code: Option<i32>,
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
        let stream = UnixStream::connect(socket)?;
        send_line(&stream, &ServiceRequest::Run(Box::new(request)), &sent)?;
        let mut lines = Lines::new(stream);
        match answer(&mut lines, Wait::Until(Instant::now() + START_TIMEOUT))? {
            SandboxAnswer::Started {} => Ok(Self { lines, code: None }),
            SandboxAnswer::Refused { reason } => Err(StartError::Refused(reason)),
            SandboxAnswer::Ended { .. } => Err(StartError::Io(ErrorKind::InvalidData.into())),
        }
    }

    /// Waits until every process in it ended, and returns the program's exit
    /// code, or 128 plus the signal that ended it.
    ///
    /// # Errors
    /// When Ruvi went away. The sandbox ended then too.
    pub fn wait(&mut self) -> io::Result<i32> {
        self.ended(Wait::Forever)
    }

    /// Like [`Self::wait`], but `None` when it still runs.
    ///
    /// # Errors
    /// As [`Self::wait`].
    pub fn try_wait(&mut self) -> io::Result<Option<i32>> {
        match self.ended(Wait::Now) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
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

    fn ended(&mut self, wait: Wait) -> io::Result<i32> {
        if let Some(code) = self.code {
            return Ok(code);
        }
        match answer(&mut self.lines, wait)? {
            SandboxAnswer::Ended { code } => {
                self.code = Some(code);
                Ok(code)
            }
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }
}

fn answer(lines: &mut Lines, wait: Wait) -> io::Result<SandboxAnswer> {
    let line = lines.next(wait)?.ok_or(ErrorKind::UnexpectedEof)?;
    Ok(serde_json::from_slice(&line.text)?)
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
