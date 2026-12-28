//! How Ruvi gives a program its files, and learns whether it started.
//!
//! bubblewrap's first process inside lives as long as the program and keeps
//! its own standard files, and any other open file would reach the program.
//! So bubblewrap gets none of the program's: its standard input is a socket
//! with them, which only Ruvi's own program in the sandbox (the trampoline)
//! reads. Among them is a pipe for its report. No other process ever has that
//! pipe, and the system closes it when the program starts, so what is in it
//! was there before.
//!
//! What bubblewrap and the trampoline print goes to a second pipe, which only
//! gives the reason of a failure and never decides whether there was one.

use std::fs::File;
use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use ruvi_core::sandbox::{ReportLine, SandboxReport};
use ruvi_plugin_sdk::services::{Lines, Wait, send_line};

/// The report just before the program starts. A reason after it means that it
/// didn't.
const STARTING: &str = "starting\n";
/// The text of the line that brings the files.
const FILES_LINE: &str = "files";
const NULL_DEVICE: &str = "/dev/null";
/// Longest reason, in bytes. A pipe holds more, so writing one never waits.
const MAX_REASON_LEN: u64 = 4096;
/// The reason when nobody gave one, such as when all was killed.
const ENDED_EARLY: &str = "it ended before its program started";

/// Ruvi's side: what the trampoline and bubblewrap said.
#[derive(Debug)]
pub(super) struct Report {
    report: PipeReader,
    printed: PipeReader,
}

/// The standard input and error of bubblewrap.
pub(super) struct Outer {
    pub stdin: OwnedFd,
    pub stderr: PipeWriter,
}

/// The trampoline's side: the files that become the program's.
#[derive(Debug)]
pub struct ProgramFiles {
    stdin: OwnedFd,
    stderr: OwnedFd,
    report: File,
}

/// Hands `stdin` and `stderr` over to the trampoline of a sandbox that is
/// started with the returned files. `None` is `/dev/null`.
pub(super) fn hand_over(
    stdin: Option<OwnedFd>,
    stderr: Option<OwnedFd>,
) -> io::Result<(Outer, Report)> {
    let null = File::options().read(true).write(true).open(NULL_DEVICE)?;
    let [stdin, stderr] = [stdin, stderr].map(|file| match file {
        Some(file) => Ok(file),
        None => null.try_clone().map(OwnedFd::from),
    });
    let (report, reporter) = io::pipe()?;
    let (printed, printer) = io::pipe()?;
    let (ours, theirs) = UnixStream::pair()?;
    // It waits in the socket, and is gone with it if nobody reads it.
    let files = [stdin?, stderr?, reporter.into()];
    let [stdin, stderr, reporter] = &files;
    let sent = [stdin.as_fd(), stderr.as_fd(), reporter.as_fd()];
    send_line(&ours, &FILES_LINE, &sent)?;
    let outer = Outer {
        stdin: theirs.into(),
        stderr: printer,
    };
    Ok((outer, Report { report, printed }))
}

impl Report {
    /// Why the program never ran, or `None` when it did. Only right once every
    /// process of the sandbox is gone.
    pub fn failure(self) -> io::Result<Option<String>> {
        let report = read_what_is_there(self.report)?;
        if let Some(reason) = report.strip_prefix(STARTING) {
            return Ok((!reason.is_empty()).then(|| reason.to_owned()));
        }
        let printed = read_what_is_there(self.printed)?;
        let last = printed.lines().rev().find_map(SandboxReport::parse_line);
        let reason = match &last {
            Some(ReportLine::Error(reason)) => reason,
            _ => printed.trim(),
        };
        let known = !reason.is_empty();
        Ok(Some(if known { reason } else { ENDED_EARLY }.to_owned()))
    }
}

impl ProgramFiles {
    /// Takes them from the standard input of this process. Programs that it
    /// starts don't get them.
    ///
    /// # Errors
    /// When they aren't there.
    pub fn receive() -> io::Result<Self> {
        let socket = io::stdin().as_fd().try_clone_to_owned()?;
        Self::receive_from(socket.into())
    }

    fn receive_from(socket: UnixStream) -> io::Result<Self> {
        let line = Lines::new(socket).next(Wait::Forever)?;
        let files = line.map(|line| line.descriptors).unwrap_or_default();
        let files: Result<[OwnedFd; 3], _> = files.try_into();
        let [stdin, stderr, report] = files.map_err(|_| io::ErrorKind::InvalidData)?;
        Ok(Self {
            stdin,
            stderr,
            report: report.into(),
        })
    }

    /// Replaces this process with `command`, which gets these files. Returns
    /// only on failure, after reporting it.
    pub fn exec(mut self, command: &mut Command) -> io::Error {
        if let Err(error) = self.report.write_all(STARTING.as_bytes()) {
            return error;
        }
        let error = command
            .stdin(Stdio::from(self.stdin))
            .stderr(Stdio::from(self.stderr))
            .exec();
        let program = command.get_program().to_string_lossy();
        // Without this Ruvi would count this process as the program.
        let _ = self
            .report
            .write_all(format!("cannot run {program}: {error}").as_bytes());
        error
    }
}

/// What was written to `pipe`, without waiting for more.
fn read_what_is_there(pipe: PipeReader) -> io::Result<String> {
    let flags = fcntl_getfl(&pipe)?;
    fcntl_setfl(&pipe, flags | OFlags::NONBLOCK)?;
    let mut text = Vec::new();
    match pipe.take(MAX_REASON_LEN).read_to_end(&mut text) {
        Err(error) if error.kind() != io::ErrorKind::WouldBlock => Err(error),
        _ => Ok(String::from_utf8_lossy(&text).into_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the service is told after `report` and `printed`.
    fn told(report: &str, printed: &str) -> Option<String> {
        let pipe = |text: &str| {
            let (reader, mut writer) = io::pipe().unwrap();
            writer.write_all(text.as_bytes()).unwrap();
            reader
        };
        let report = Report {
            report: pipe(report),
            printed: pipe(printed),
        };
        report.failure().unwrap()
    }

    #[test]
    fn only_the_report_says_that_a_program_ran() {
        assert_eq!(told("starting\n", ""), None);
        assert_eq!(told("starting\n", "bwrap: something\n"), None);
        assert_eq!(told("starting\nno program", ""), Some("no program".into()));
        for (printed, reason) in [
            ("", ENDED_EARLY),
            ("\n", ENDED_EARLY),
            ("bwrap: cannot\n", "bwrap: cannot"),
            ("starting\n", "starting"),
            ("ruvi-sandbox: error: no Landlock\n", "no Landlock"),
        ] {
            assert_eq!(told("", printed).as_deref(), Some(reason), "{printed:?}");
        }
    }

    #[test]
    fn a_sandbox_that_never_read_its_files_is_a_failure() {
        let (outer, report) = hand_over(None, None).unwrap();
        drop(outer);
        assert_eq!(report.failure().unwrap().as_deref(), Some(ENDED_EARLY));
    }

    /// Why: a pipe that somebody still holds must not make Ruvi wait.
    #[test]
    fn a_report_is_read_without_waiting() {
        let (outer, report) = hand_over(None, None).unwrap();
        let files = ProgramFiles::receive_from(outer.stdin.into()).unwrap();
        assert_eq!(report.failure().unwrap().as_deref(), Some(ENDED_EARLY));
        drop(files);
    }

    #[test]
    fn no_program_gets_the_files_that_were_handed_over() {
        let (outer, _report) = hand_over(None, None).unwrap();
        let files = ProgramFiles::receive_from(outer.stdin.into()).unwrap();
        let report = OwnedFd::from(files.report);
        for file in [&files.stdin, &files.stderr, &report] {
            let flags = rustix::io::fcntl_getfd(file).unwrap();
            assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));
        }
    }

    #[test]
    fn anything_but_the_three_files_is_refused() {
        let null = File::open(NULL_DEVICE).unwrap();
        for count in 0..3 {
            let (ours, theirs) = UnixStream::pair().unwrap();
            send_line(&ours, &FILES_LINE, &vec![null.as_fd(); count]).unwrap();
            assert!(ProgramFiles::receive_from(theirs).is_err(), "{count}");
        }
        let (ours, theirs) = UnixStream::pair().unwrap();
        drop(ours);
        assert!(ProgramFiles::receive_from(theirs).is_err());
    }
}
