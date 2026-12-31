//! One sandbox, from its start until nothing of it is left: a service's own,
//! or one that a service asked for.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, ExitStatus, Stdio};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{Errno, FdFlags, fcntl_setfd};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use ruvi_core::sandbox::{
    BWRAP_BLOCK_FD, BWRAP_INFO_FD, ChildSandbox, Scope, ServiceBubblewrap, Trampoline,
    one_start_at_a_time,
};

use super::handover::{Report, hand_over};

/// Longest answer of bubblewrap about its first process.
const MAX_INFO_LEN: u64 = 4096;
/// Its field with the process number.
const INFO_CHILD_PID: &str = "child-pid";
/// Its field with the inode of that process's PID namespace.
const INFO_PID_NAMESPACE: &str = "pid-namespace";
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
    /// first. `None` when there never was one, or it ended before Ruvi could
    /// watch it. Nothing runs inside then, now or later.
    first: Option<First>,
}

/// Where a program's processes are numbered (its PID namespace).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Namespace {
    device: u64,
    inode: u64,
}

/// The namespace of the process `pid`.
///
/// # Errors
/// When it is gone, or belongs to somebody else.
pub fn namespace_of(pid: u32) -> io::Result<Namespace> {
    let meta = std::fs::metadata(format!("/proc/{pid}/ns/pid"))?;
    Ok(Namespace {
        device: meta.dev(),
        inode: meta.ino(),
    })
}

#[derive(Debug)]
struct First {
    process: OwnedFd,
    namespace: Namespace,
}

/// What bubblewrap tells about its first process.
#[derive(Clone, Copy, Debug)]
struct Told {
    pid: u32,
    /// The inode of its PID namespace, which nothing outside it has.
    namespace: u64,
}

impl First {
    /// The process that bubblewrap `told`. `None` when it is gone: bubblewrap
    /// tells it before it makes the mounts, and that can fail.
    fn of(told: Told) -> io::Result<Option<Self>> {
        match pidfd(told.pid) {
            Ok(process) => Self::watched(process, told),
            Err(error) if error.raw_os_error() == Some(Errno::SRCH.raw_os_error()) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The same, for the `process` that had the number when it was opened.
    fn watched(process: OwnedFd, told: Told) -> io::Result<Option<Self>> {
        let namespace = namespace_of(told.pid);
        // Only now: until it ends, the number is its own.
        if has_ended(&process)? {
            return Ok(None);
        }
        let namespace = namespace?;
        let is_told = namespace.inode == told.namespace;
        Ok(is_told.then_some(Self { process, namespace }))
    }
}

/// Starts `command`, which inherits `files` beside its standard ones. While
/// that happens, anything else this process started would inherit them too. So
/// in a process that has a [`super::SandboxBroker`], every program must be
/// started here, or under [`one_start_at_a_time`].
///
/// # Errors
/// When it can't be started.
pub fn spawn_with_files(command: &mut Command, files: &[BorrowedFd<'_>]) -> io::Result<Child> {
    let _turn = one_start_at_a_time();
    let mark = |flags| files.iter().try_for_each(|file| fcntl_setfd(file, flags));
    let child = mark(FdFlags::empty()).map_err(io::Error::from);
    let child = child.and_then(|()| command.spawn());
    mark(FdFlags::CLOEXEC)?;
    child
}

impl Running {
    /// Starts a service with `line`, which begins with bubblewrap
    /// (`SandboxLauncher::service_command_line`), and nothing but `env`, in
    /// `scope` when there is one. What it says goes to `log`. It ends when the thread that calls this ends.
    ///
    /// # Errors
    /// When bubblewrap can't be started or watched.
    pub fn service(
        line: &[OsString],
        env: impl IntoIterator<Item = (OsString, OsString)>,
        scope: Option<&Scope>,
        log: File,
    ) -> io::Result<Self> {
        let (bubblewrap, args) = line.split_first().ok_or(io::ErrorKind::InvalidInput)?;
        let (info, info_inside) = io::pipe()?;
        let (go_inside, go) = io::pipe()?;
        let number = |file: &dyn AsRawFd| file.as_raw_fd().to_string();
        let mut line = vec![bubblewrap.clone()];
        line.extend([BWRAP_INFO_FD, &number(&info_inside)].map(OsString::from));
        line.extend([BWRAP_BLOCK_FD, &number(&go_inside)].map(OsString::from));
        line.extend_from_slice(args);
        let line = match scope {
            Some(scope) => scope.wrap(line),
            None => line,
        };
        let mut command = Command::new(&line[0]);
        command
            .args(&line[1..])
            .env_clear()
            .envs(env)
            .envs(scope.map(Scope::var))
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        let child = spawn_with_files(&mut command, &[info_inside.as_fd(), go_inside.as_fd()])?;
        drop((info_inside, go_inside));
        Self::watch(child, info, go)
    }

    /// Starts `sandbox`. It ends when the thread that calls this ends. The
    /// report says whether its program ran, once it ended.
    pub(super) fn start(
        bubblewrap: &ServiceBubblewrap,
        trampoline: &Trampoline,
        sandbox: &ChildSandbox,
        files: Files,
    ) -> io::Result<(Self, Report)> {
        let (info, info_inside) = io::pipe()?;
        let (go_inside, go) = io::pipe()?;
        let made = sandbox.command(trampoline, info_inside.as_fd(), go_inside.as_fd())?;
        let [stdin, stdout, stderr] = files;
        let (outer, report) = hand_over(stdin, stderr)?;
        let mut command = Command::new(bubblewrap.path());
        command
            .args(&made.args)
            .env_clear()
            .current_dir("/")
            .stdin(outer.stdin)
            .stdout(stdout.map_or_else(Stdio::null, Stdio::from))
            .stderr(outer.stderr);
        let mut inherited = vec![info_inside.as_fd(), go_inside.as_fd()];
        inherited.extend(made.files.iter().map(|file| file.as_fd()));
        let child = spawn_with_files(&mut command, &inherited)?;
        // It must end when bubblewrap closes it.
        drop((info_inside, go_inside));
        Ok((Self::watch(child, info, go)?, report))
    }

    /// Finds the processes of bubblewrap, and lets the program start.
    fn watch(child: Child, info: io::PipeReader, go: io::PipeWriter) -> io::Result<Self> {
        let told = first_process(info);
        let opened = pidfd(child.id()).and_then(|outside| {
            let first = match &told {
                Ok(Some(told)) => First::of(*told)?,
                Ok(None) => None,
                Err(error) => return Err(io::Error::new(error.kind(), error.to_string())),
            };
            Ok((outside, first))
        });
        let (outside, first) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                give_up(child, &told, go);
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

    /// Where its programs run. `None` when nothing runs there.
    #[must_use]
    pub fn namespace(&self) -> Option<Namespace> {
        self.first.as_ref().map(|first| first.namespace)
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
        // bubblewrap can have ended without the program inside: somebody killed
        // it before it tied the two. So the inside always gets the signal.
        let inside = self.first.as_ref().map(|first| kill_inside(&first.process));
        if kill && self.first.is_none() {
            self.child.kill()?;
        }
        inside.transpose()?;
        let status = self.child.wait()?;
        if let Some(first) = &self.first {
            wait_for(&mut [PollFd::new(&first.process, PollFlags::IN)])?;
        }
        Ok(status)
    }
}

fn kill_inside(process: &OwnedFd) -> io::Result<()> {
    match pidfd_send_signal(process, Signal::KILL) {
        Ok(()) | Err(Errno::SRCH) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Ends a sandbox that can't be watched. What is inside starts once `go`
/// closes, also without bubblewrap around it, so it ends first.
fn give_up(mut child: Child, told: &io::Result<Option<Told>>, go: io::PipeWriter) {
    let is_over = match told {
        Ok(Some(told)) => match First::of(*told) {
            Ok(Some(first)) => kill_inside(&first.process).is_ok(),
            Ok(None) => true,
            Err(_) => false,
        },
        Ok(None) => true,
        Err(_) => false,
    };
    if !is_over {
        // It waits for ever and does nothing.
        std::mem::forget(go);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// `status` as a shell tells it.
fn exit_code(status: ExitStatus) -> i32 {
    let signal = status.signal().map(|signal| SIGNAL_CODE_BASE + signal);
    status.code().or(signal).unwrap_or(SIGNAL_CODE_BASE)
}

fn has_ended(process: &OwnedFd) -> io::Result<bool> {
    let now = Timespec::default();
    Ok(poll(&mut [PollFd::new(process, PollFlags::IN)], Some(&now))? > 0)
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
fn first_process(info: io::PipeReader) -> io::Result<Option<Told>> {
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
    let told = pid.zip(info[INFO_PID_NAMESPACE].as_u64());
    let (pid, namespace) = told.ok_or(io::ErrorKind::InvalidData)?;
    Ok(Some(Told { pid, namespace }))
}

fn pidfd(pid: u32) -> io::Result<OwnedFd> {
    let pid = i32::try_from(pid).ok().and_then(Pid::from_raw);
    let pid = pid.ok_or(io::ErrorKind::InvalidData)?;
    Ok(pidfd_open(pid, PidfdFlags::empty())?)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::*;

    /// A program that waits for its input to close, as the one in a sandbox
    /// does, and then makes `file`.
    fn waiting(file: &Path) -> (Child, io::PipeWriter) {
        let (gate, go) = io::pipe().unwrap();
        let child = Command::new("/bin/sh")
            .args(["-c", "read x; : > \"$0\""])
            .arg(file)
            .stdin(gate)
            .spawn()
            .unwrap();
        (child, go)
    }

    fn sleeping() -> Child {
        Command::new("/bin/sleep").arg("30").spawn().unwrap()
    }

    fn told(pid: u32) -> Told {
        let namespace = namespace_of(pid).unwrap().inode;
        Told { pid, namespace }
    }

    /// `told` in the words of bubblewrap.
    fn info(told: Told) -> io::PipeReader {
        let (info, mut says) = io::pipe().unwrap();
        let Told { pid, namespace } = told;
        let fields = format!("\"child-pid\": {pid}, \"pid-namespace\": {namespace}");
        write!(says, "{{{fields}}}").unwrap();
        info
    }

    /// Why: what waits inside starts when the gate closes, and bubblewrap may
    /// not have tied it to itself yet.
    #[test]
    fn what_cannot_be_watched_never_starts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("made");

        // bubblewrap didn't say which process is inside.
        let (mut inside, go) = waiting(&file);
        let (info, mut says) = io::pipe().unwrap();
        says.write_all(b"nothing").unwrap();
        drop(says);
        assert!(Running::watch(sleeping(), info, go).is_err());
        std::thread::sleep(Duration::from_millis(200));
        assert!(inside.try_wait().unwrap().is_none() && !file.exists());
        inside.kill().unwrap();
        inside.wait().unwrap();

        // It did, and the rest failed.
        let (mut inside, go) = waiting(&file);
        give_up(sleeping(), &Ok(Some(told(inside.id()))), go);
        assert_eq!(inside.wait().unwrap().signal(), Some(9));
        assert!(!file.exists());
    }

    /// Why: bubblewrap says which process is the first inside before it makes
    /// the mounts, so one that can't be made ends that process early. That is
    /// a program that never ran, not one that Ruvi refused.
    #[test]
    fn a_sandbox_that_ends_before_it_is_watched_is_a_failed_one() {
        let mut inside = sleeping();
        let told = told(inside.id());
        let ends = || {
            let bubblewrap = Command::new("/bin/false").spawn().unwrap();
            let go = io::pipe().unwrap().1;
            let running = Running::watch(bubblewrap, info(told), go).unwrap();
            assert_eq!(running.namespace(), None);
            assert_eq!(running.finish(false).unwrap().code(), Some(1));
        };

        // It ended, and bubblewrap hasn't asked how yet.
        let process = pidfd(told.pid).unwrap();
        inside.kill().unwrap();
        wait_for(&mut [PollFd::new(&process, PollFlags::IN)]).unwrap();
        ends();

        // Nothing is left of it, since a moment ago or for longer.
        inside.wait().unwrap();
        assert!(First::watched(process, told).unwrap().is_none());
        ends();
    }

    /// Why: only a process of the sandbox may be watched or ended with it.
    #[test]
    fn a_process_of_another_namespace_is_left_alone() {
        let mut other = sleeping();
        let mut told = told(other.id());
        told.namespace += 1;
        let go = || io::pipe().unwrap().1;

        let running = Running::watch(sleeping(), info(told), go()).unwrap();
        assert_eq!(running.namespace(), None);
        running.finish(true).unwrap();
        give_up(sleeping(), &Ok(Some(told)), go());

        std::thread::sleep(Duration::from_millis(200));
        assert!(other.try_wait().unwrap().is_none());
        other.kill().unwrap();
        other.wait().unwrap();
    }

    /// Why: without the namespace, nothing says whose number it is.
    #[test]
    fn a_first_process_without_a_namespace_is_an_error() {
        let (info, mut says) = io::pipe().unwrap();
        says.write_all(b"{\"child-pid\": 1}").unwrap();
        drop(says);
        assert!(first_process(info).is_err());
    }

    /// Why: somebody can kill bubblewrap alone, and Ruvi would wait for ever.
    #[test]
    fn what_is_inside_ends_when_bubblewrap_is_gone() {
        let (outer, mut inner) = (sleeping(), sleeping());
        let first = First {
            process: pidfd(inner.id()).unwrap(),
            namespace: namespace_of(inner.id()).unwrap(),
        };
        let mut running = Running {
            outside: pidfd(outer.id()).unwrap(),
            child: outer,
            first: Some(first),
        };
        running.child.kill().unwrap();
        let start = Instant::now();
        running.finish(false).unwrap();
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!(inner.wait().unwrap().signal(), Some(9));
    }
}
