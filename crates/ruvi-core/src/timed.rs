//! Programs that Ruvi runs in a project and that must end in time. What the
//! project holds can make one wait for ever, as Git does for a config that
//! includes a pipe.

use std::collections::BTreeMap;
use std::io::{self, Read as _};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

/// Between two looks at whether it has ended.
const PAUSE: Duration = Duration::from_millis(2);
/// The most memory each may fill. Git reads some files of a project whole.
#[cfg(target_os = "linux")]
const MOST_MEMORY: u64 = 1024 * 1024 * 1024;

/// The programs that run now, by their process. One that has ended leaves
/// before its number can be another's.
struct Running {
    children: BTreeMap<u32, Child>,
    /// Ruvi is closing.
    closed: bool,
}

static RUNNING: Mutex<Running> = Mutex::new(Running {
    children: BTreeMap::new(),
    closed: false,
});

fn running() -> MutexGuard<'static, Running> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends every program that still runs, and starts no other. For when Ruvi
/// closes: nothing else would end them.
pub fn end_all() {
    let mut running = running();
    running.closed = true;
    for (_, mut child) in std::mem::take(&mut running.children) {
        // Nobody asks any more.
        let _ = end(&mut child);
    }
}

/// How `command` ended and what it wrote. It is killed at `deadline` with
/// every program that it started, and ends when it writes more than `most`
/// bytes, because nobody reads them.
///
/// # Errors
/// What the system says, or that it didn't end in time.
pub(crate) fn run_until(
    command: Command,
    most: u64,
    deadline: Instant,
) -> io::Result<(ExitStatus, Vec<u8>)> {
    run(command, Stdio::null(), None, most, deadline)
}

/// As [`run_until`]; `errors` gets what it writes to its standard error, and
/// no file that it writes may have more than `largest` bytes.
pub(crate) fn run_with_files(
    command: Command,
    errors: Stdio,
    largest: u64,
    most: u64,
    deadline: Instant,
) -> io::Result<(ExitStatus, Vec<u8>)> {
    run(command, errors, Some(largest), most, deadline)
}

fn run(
    mut command: Command,
    errors: Stdio,
    largest: Option<u64>,
    most: u64,
    deadline: Instant,
) -> io::Result<(ExitStatus, Vec<u8>)> {
    let (told, stdout) = io::pipe()?;
    command.stdin(Stdio::null()).stdout(stdout).stderr(errors);
    // A group of its own, to end what it starts with it.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let id = start(&mut command, largest)?;
    // It has the other end of the pipe.
    drop(command);
    let (say, said) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = told.take(most).read_to_end(&mut bytes).map(|_| bytes);
        // Nobody waits for it after the deadline.
        let _ = say.send(read);
    });
    let status = wait_until(id, deadline)?;
    // A program that it left behind can keep the pipe open.
    let left = deadline.saturating_duration_since(Instant::now());
    let said = said.recv_timeout(left.max(PAUSE)).map_err(|_| late())??;
    Ok((status, said))
}

fn late() -> io::Error {
    io::Error::other("it didn't answer")
}

fn start(command: &mut Command, largest: Option<u64>) -> io::Result<u32> {
    let mut running = running();
    if running.closed {
        return Err(io::Error::other("Ruvi is closing"));
    }
    let child = {
        // Whoever starts another program in this moment has files open for it.
        #[cfg(target_os = "linux")]
        let _turn = crate::sandbox::one_start_at_a_time();
        command.spawn()?
    };
    #[cfg(target_os = "linux")]
    limit(&child, largest);
    #[cfg(not(target_os = "linux"))]
    let _ = largest;
    let id = child.id();
    running.children.insert(id, child);
    Ok(id)
}

/// Files that it only maps don't count, so a large repository still fits.
#[cfg(target_os = "linux")]
fn limit(child: &Child, largest: Option<u64>) {
    use rustix::process::{Pid, Resource, Rlimit, prlimit};
    let set = |what: Resource, most: u64| {
        let most = Rlimit {
            current: Some(most),
            maximum: Some(most),
        };
        // It fails only for one that has ended.
        let _ = prlimit(Some(Pid::from_child(child)), what, most);
    };
    set(Resource::Data, MOST_MEMORY);
    if let Some(largest) = largest {
        set(Resource::Fsize, largest);
    }
}

/// Whether `child` has ended. It is not waited for yet, so that its number
/// stays its own.
#[cfg(unix)]
fn has_ended(child: &Child) -> bool {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
    let look = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    // It fails only when there is no such child.
    !matches!(waitid(WaitId::Pid(Pid::from_child(child)), look), Ok(None))
}

#[cfg(not(unix))]
fn has_ended(child: &mut Child) -> bool {
    !matches!(child.try_wait(), Ok(None))
}

/// Kills every program of the group of `child` that still runs, and says how
/// `child` ended.
fn end(child: &mut Child) -> io::Result<ExitStatus> {
    #[cfg(unix)]
    let _ = rustix::process::kill_process_group(
        rustix::process::Pid::from_child(child),
        rustix::process::Signal::KILL,
    );
    // It fails only for one that has ended.
    let _ = child.kill();
    child.wait()
}

/// How the program `id` ended. At `deadline` it is killed.
fn wait_until(id: u32, deadline: Instant) -> io::Result<ExitStatus> {
    loop {
        {
            let mut running = running();
            let child = running.children.get_mut(&id).ok_or_else(late)?;
            let ended = has_ended(child);
            if ended || Instant::now() >= deadline {
                let mut child = running.children.remove(&id).ok_or_else(late)?;
                let status = end(&mut child)?;
                return if ended { Ok(status) } else { Err(late()) };
            }
        }
        std::thread::sleep(PAUSE);
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "timed_tests.rs"]
mod tests;
