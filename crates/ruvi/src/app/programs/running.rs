//! One program while it runs: reads what it prints, and ends it with all it
//! started when the user or a limit says so.

use std::io::{PipeReader, Read, Write};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, WaitIdStatus, kill_process_group, waitid,
};
#[cfg(test)]
use ruvi_modal::ex_run::ProgramRunner;
use ruvi_modal::ex_run::{ProgramEnd, ProgramOutput};

use super::Shell;

/// How often a silent program is looked at.
const CHECK: Duration = Duration::from_millis(20);
/// How long a program has to end by itself after Ctrl-C.
const GRACE: Duration = Duration::from_millis(500);
/// How long nothing is printed before a program that ended counts as done,
/// although one it left behind (`:!viewer file &`) could still print.
const LEFT_BEHIND: Duration = Duration::from_millis(200);
const CHUNK_BYTES: usize = 64 * 1024;
/// Chunks read ahead of the editor.
const CHUNKS_AHEAD: usize = 16;

struct Running {
    child: Child,
    /// The program's process group, which what it starts belongs to.
    group: Pid,
    /// Closed once nothing can print any more.
    chunks: Receiver<Vec<u8>>,
    printed: Vec<u8>,
    max_printed: usize,
}

impl Shell {
    /// Runs `command` on a background worker thread and invokes `done` once it
    /// finishes, stops on `cancel`, hits the output limit, or asks for the
    /// keyboard.
    pub(super) fn spawn(
        &self,
        command: String,
        input: Option<String>,
        cancel: Arc<AtomicBool>,
        done: impl FnOnce(Result<ProgramOutput, String>) + Send + 'static,
    ) -> std::io::Result<()> {
        let path = self.path.clone();
        let max_printed = self.max_printed;
        thread::Builder::new()
            .name("ruvi-program".to_owned())
            .spawn(move || {
                let result = run_command(&path, max_printed, &command, input, || {
                    cancel.load(Ordering::SeqCst)
                });
                done(result);
            })?;
        Ok(())
    }
}

#[cfg(test)]
impl ProgramRunner for Shell {
    fn run(&self, command: &str, input: Option<String>) -> Result<ProgramOutput, String> {
        run_command(&self.path, self.max_printed, command, input, || {
            self.interrupt.interrupted()
        })
    }
}

fn run_command(
    path: &Path,
    max_printed: usize,
    command: &str,
    input: Option<String>,
    interrupted: impl Fn() -> bool,
) -> Result<ProgramOutput, String> {
    let mut running = Running::start(path, max_printed, command, input)
        .map_err(|err| format!("Cannot run {}: {err}", path.display()))?;
    let ended = running.follow(interrupted).map_err(|err| err.to_string())?;
    Ok(ProgramOutput {
        printed: running.printed,
        ended,
    })
}

impl Running {
    fn start(
        shell_path: &Path,
        max_printed: usize,
        command: &str,
        input: Option<String>,
    ) -> std::io::Result<Self> {
        let (reader, writer) = std::io::pipe()?;
        // The command goes away here, and with it Ruvi's end of the pipe.
        let mut child = Command::new(shell_path)
            .arg("-c")
            .arg(command)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .process_group(0)
            .spawn()?;
        if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
            // A program may end without reading it all.
            thread::spawn(move || stdin.write_all(input.as_bytes()));
        }
        Ok(Self {
            group: Pid::from_child(&child),
            child,
            chunks: read_chunks(reader),
            printed: Vec::new(),
            max_printed,
        })
    }

    /// Waits until the program and whatever else prints for it are done.
    fn follow(&mut self, interrupted: impl Fn() -> bool) -> std::io::Result<ProgramEnd> {
        let mut prints = true;
        // Since when the program is over and nothing came from what it left behind.
        let mut quiet_since = Instant::now();
        loop {
            let status = self.child.try_wait()?;
            let before = self.printed.len();
            if prints {
                prints = self.take_chunk();
            } else {
                thread::sleep(CHECK);
            }
            if status.is_none() || self.printed.len() > before {
                quiet_since = Instant::now();
            }
            if let Some(status) = status
                && (!prints || quiet_since.elapsed() >= LEFT_BEHIND)
            {
                return Ok(status.code().map_or(ProgramEnd::Killed, ProgramEnd::Code));
            }
            let stop = if self.printed.len() > self.max_printed {
                self.printed.truncate(self.max_printed);
                ProgramEnd::TooMuch
            } else if interrupted() {
                ProgramEnd::Stopped
            } else if self.waits_for_keyboard() {
                ProgramEnd::WantedKeyboard
            } else {
                continue;
            };
            self.stop()?;
            return Ok(stop);
        }
    }

    /// Reads on for a moment; `false` once nothing can print any more.
    fn take_chunk(&mut self) -> bool {
        match self.chunks.recv_timeout(CHECK) {
            Ok(chunk) => self.printed.extend(chunk),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
        true
    }

    /// Whether the system paused the program for using the terminal, which
    /// is Ruvi's.
    fn waits_for_keyboard(&self) -> bool {
        let look = WaitIdOptions::STOPPED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        let status = waitid(WaitId::Pid(self.group), look).ok().flatten();
        let signal = status.as_ref().and_then(WaitIdStatus::stopping_signal);
        signal.is_some_and(|signal| {
            [Signal::TTIN, Signal::TTOU]
                .map(Signal::as_raw)
                .contains(&signal)
        })
    }

    /// Ends the program and what it started: Ctrl-C first, so that it can
    /// clean up. It isn't waited for before the end, which keeps its number
    /// from going to another program.
    fn stop(&mut self) -> std::io::Result<()> {
        let _ = kill_process_group(self.group, Signal::INT);
        let deadline = Instant::now() + GRACE;
        while Instant::now() < deadline {
            // What it still prints is dropped, so that it can go on to its end.
            if matches!(
                self.chunks.recv_timeout(CHECK),
                Err(RecvTimeoutError::Disconnected)
            ) {
                break;
            }
        }
        let _ = kill_process_group(self.group, Signal::KILL);
        self.child.wait().map(drop)
    }
}

/// Reads on a thread, so that the editor can look at the time and at Ctrl-C.
fn read_chunks(mut reader: PipeReader) -> Receiver<Vec<u8>> {
    let (sender, chunks) = sync_channel(CHUNKS_AHEAD);
    thread::spawn(move || {
        let mut chunk = vec![0; CHUNK_BYTES];
        while let Ok(len @ 1..) = reader.read(&mut chunk) {
            if sender.send(chunk[..len].to_vec()).is_err() {
                break;
            }
        }
    });
    chunks
}

#[cfg(test)]
#[path = "running_tests.rs"]
mod tests;
