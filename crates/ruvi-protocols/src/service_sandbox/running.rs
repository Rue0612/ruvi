//! One sandbox, from its start until nothing of it is left: a service's own,
//! or one that a service asked for.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Mutex, PoisonError};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::{Errno, FdFlags, fcntl_setfd};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use ruvi_core::sandbox::{
    BWRAP_BLOCK_FD, BWRAP_INFO_FD, ChildSandbox, ServiceBubblewrap, Trampoline,
};

/// Longest answer of bubblewrap about its first process.
const MAX_INFO_LEN: u64 = 4096;
/// Its field with the process number.
const INFO_CHILD_PID: &str = "child-pid";
/// What a shell adds to the signal that ended a program.
const SIGNAL_CODE_BASE: i32 = 128;

/// Standard input, output and error of a sandbox; `None` is `/dev/null`.
pub(super) type Files = [Option<OwnedFd>; 3];

/// A sandbox that was started.
#[derive(Debug)]
pub struct Running {
    /// bubblewrap itself, outside.
    child: Child,
    outside: OwnedFd,
    /// The first process inside: when it ends, the kernel ends all others
    /// first. `None` when bubblewrap failed before there was one.
    first: Option<OwnedFd>,
}

/// Starts `command`, which inherits `files` beside its standard ones. While
/// that happens, anything else this process started would inherit them too. So
/// in a process that has a [`super::SandboxBroker`], every program must be
/// started here.
///
/// # Errors
/// When it can't be started.
pub fn spawn_with_files(command: &mut Command, files: &[BorrowedFd<'_>]) -> io::Result<Child> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let mark = |flags| files.iter().try_for_each(|file| fcntl_setfd(file, flags));
    let child = mark(FdFlags::empty()).map_err(io::Error::from);
    let child = child.and_then(|()| command.spawn());
    mark(FdFlags::CLOEXEC)?;
    child
}

impl Running {
    /// Starts a service with `line`, which begins with bubblewrap
    /// (`SandboxLauncher::service_command_line`), and nothing but `env`. What
    /// it says goes to `log`. It ends when the thread that calls this ends.
    ///
    /// # Errors
    /// When bubblewrap can't be started or watched.
    pub fn service(
        line: &[OsString],
        env: impl IntoIterator<Item = (OsString, OsString)>,
        log: File,
    ) -> io::Result<Self> {
        let (bubblewrap, args) = line.split_first().ok_or(io::ErrorKind::InvalidInput)?;
        let (info, info_inside) = io::pipe()?;
        let (go_inside, go) = io::pipe()?;
        let number = |file: &dyn AsRawFd| file.as_raw_fd().to_string();
        let mut command = Command::new(bubblewrap);
        command
            .args([BWRAP_INFO_FD, &number(&info_inside)])
            .args([BWRAP_BLOCK_FD, &number(&go_inside)])
            .args(args)
            .env_clear()
            .envs(env)
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        let child = spawn_with_files(&mut command, &[info_inside.as_fd(), go_inside.as_fd()])?;
        drop((info_inside, go_inside));
        Self::watch(child, info, go)
    }

    /// Starts `sandbox`. It ends when the thread that calls this ends.
    pub(super) fn start(
        bubblewrap: &ServiceBubblewrap,
        trampoline: &Trampoline,
        sandbox: &ChildSandbox,
        files: Files,
    ) -> io::Result<Self> {
        let (info, info_inside) = io::pipe()?;
        let (go_inside, go) = io::pipe()?;
        let made = sandbox.command(trampoline, info_inside.as_fd(), go_inside.as_fd())?;
        let [stdin, stdout, stderr] = files.map(|file| file.map_or_else(Stdio::null, Stdio::from));
        let mut command = Command::new(bubblewrap.path());
        command
            .args(&made.args)
            .env_clear()
            .current_dir("/")
            .stdin(stdin)
            .stdout(stdout)
            .stderr(stderr);
        let mut inherited = vec![info_inside.as_fd(), go_inside.as_fd()];
        inherited.extend(made.files.iter().map(|file| file.as_fd()));
        let child = spawn_with_files(&mut command, &inherited)?;
        // It must end when bubblewrap closes it.
        drop((info_inside, go_inside));
        Self::watch(child, info, go)
    }

    /// Finds the processes of bubblewrap, and lets the program start.
    fn watch(mut child: Child, info: io::PipeReader, go: io::PipeWriter) -> io::Result<Self> {
        // Nothing runs inside yet, so these can't be about another process
        // that got the same number.
        let opened = pidfd(child.id()).and_then(|outside| Ok((outside, first_process(info)?)));
        let (outside, first) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                child.kill()?;
                child.wait()?;
                return Err(error);
            }
        };
        drop(go);
        Ok(Self {
            child,
            outside,
            first,
        })
    }

    /// Waits until the program ends, or one of `ends` has something to read or
    /// closes, and then until every process is gone. Returns the exit code.
    pub(super) fn wait(self, ends: [BorrowedFd<'_>; 2]) -> io::Result<i32> {
        let mut watched = [self.outside.as_fd(), ends[0], ends[1]]
            .map(|file| PollFd::from_borrowed_fd(file, PollFlags::IN | PollFlags::RDHUP));
        // It also ends when it can't be watched.
        let ended = wait_for(&mut watched).is_ok() && !watched[0].revents().is_empty();
        self.finish(!ended).map(exit_code)
    }

    /// Readable once the program ended.
    #[must_use]
    pub fn ended(&self) -> BorrowedFd<'_> {
        self.outside.as_fd()
    }

    /// Waits until every process is gone, after ending them if `kill`.
    ///
    /// # Errors
    /// When the system can't end or watch them.
    pub fn finish(mut self, kill: bool) -> io::Result<ExitStatus> {
        if kill {
            match &self.first {
                Some(first) => match pidfd_send_signal(first, Signal::KILL) {
                    Ok(()) | Err(Errno::SRCH) => {}
                    Err(error) => return Err(error.into()),
                },
                None => self.child.kill()?,
            }
        }
        let status = self.child.wait()?;
        if let Some(first) = &self.first {
            wait_for(&mut [PollFd::new(first, PollFlags::IN)])?;
        }
        Ok(status)
    }
}

/// `status` as a shell tells it.
fn exit_code(status: ExitStatus) -> i32 {
    let signal = status.signal().map(|signal| SIGNAL_CODE_BASE + signal);
    status.code().or(signal).unwrap_or(SIGNAL_CODE_BASE)
}

/// Blocks until something happens on one of `watched`.
fn wait_for(watched: &mut [PollFd<'_>]) -> io::Result<()> {
    loop {
        match poll(watched, None) {
            Err(Errno::INTR) => {}
            other => return other.map(drop).map_err(io::Error::from),
        }
    }
}

/// The first process inside, as bubblewrap tells it.
fn first_process(info: io::PipeReader) -> io::Result<Option<OwnedFd>> {
    let mut text = String::new();
    File::from(OwnedFd::from(info))
        .take(MAX_INFO_LEN)
        .read_to_string(&mut text)?;
    if text.is_empty() {
        return Ok(None);
    }
    let info: serde_json::Value = serde_json::from_str(&text)?;
    let pid = info[INFO_CHILD_PID].as_u64();
    let pid = pid.and_then(|pid| u32::try_from(pid).ok());
    pidfd(pid.ok_or(io::ErrorKind::InvalidData)?).map(Some)
}

fn pidfd(pid: u32) -> io::Result<OwnedFd> {
    let pid = i32::try_from(pid).ok().and_then(Pid::from_raw);
    let pid = pid.ok_or(io::ErrorKind::InvalidData)?;
    Ok(pidfd_open(pid, PidfdFlags::empty())?)
}
