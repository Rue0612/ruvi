//! Runs the tools that write a package (`tar`, `unzip`, `git`) with a limit
//! on what they may put on the disk. An archive's own size list can lie, so
//! the directory is measured while the tool works and once more at the end.

use std::ffi::OsStr;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use super::download::{BYTES_PER_MIB, MAX_FILE_BYTES, check, start_error};
use crate::sandbox::system_command;

/// What one tool may do in its directory.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    /// Size of all files together.
    pub(super) total_bytes: u64,
    /// Files, directories and links together.
    pub(super) entries: usize,
    /// Size of a single file `git` writes ([`super::git`]).
    pub(super) file_bytes: u64,
    pub(super) time: Duration,
}

/// The largest package today, clangd, unpacks to about 225 MB; the one with
/// the most files, `lua_ls`, has about 1300.
pub(super) const PACKAGE_LIMITS: Limits = Limits {
    total_bytes: 2 * MAX_FILE_BYTES,
    entries: 100_000,
    file_bytes: MAX_FILE_BYTES,
    time: Duration::from_secs(60 * 60),
};

/// Largest text a tool may print; the longest is a repository's list of tags.
const MAX_OUTPUT_BYTES: u64 = 16 * BYTES_PER_MIB;
/// Pause between two checks: short at first, for tools that finish at once.
const FIRST_PAUSE: Duration = Duration::from_millis(1);
const LONGEST_PAUSE: Duration = Duration::from_millis(100);

/// Unpacks with `program` into `dir`, stopping it past `limits`.
pub(super) fn unpack(
    program: &str,
    args: &[&OsStr],
    dir: &Path,
    limits: &Limits,
) -> Result<(), String> {
    let output = run(system_command(program).args(args), program, dir, limits)?;
    check(program, &output)
}

/// Runs `command`, which writes into `dir`, and returns what it printed.
/// Past a limit it is killed and the error names the limit; the caller
/// deletes `dir`.
pub(super) fn run(
    command: &mut Command,
    program: &str,
    dir: &Path,
    limits: &Limits,
) -> Result<Output, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| start_error(program, &e))?;
    let stdout = read_in_background(child.stdout.take());
    let stderr = read_in_background(child.stderr.take());
    let deadline = Instant::now() + limits.time;
    let within = || measure(dir, limits).map(drop);
    let finished = wait_within(&mut child, deadline, within).and_then(|status| {
        Ok(Output {
            status,
            stdout: printed(&stdout, deadline)?,
            stderr: printed(&stderr, deadline)?,
        })
    });
    if finished.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    finished.map_err(|e| format!("{program} stopped: {e}"))
}

/// How `child` ended. An error of `within`, asked again and again, or the
/// deadline comes first; the caller then kills it.
pub(super) fn wait_within(
    child: &mut Child,
    deadline: Instant,
    within: impl Fn() -> Result<(), String>,
) -> Result<std::process::ExitStatus, String> {
    let mut pause = FIRST_PAUSE;
    loop {
        let status = child.try_wait().map_err(|e| e.to_string())?;
        // After the exit too: a small tool can finish between two checks.
        within()?;
        if let Some(status) = status {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            return Err(too_slow());
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(LONGEST_PAUSE);
    }
}

/// The size of the largest file in `dir`. Fails when `dir` holds more than
/// `limits` allow, or cannot be read whole.
pub(super) fn measure(dir: &Path, limits: &Limits) -> Result<u64, String> {
    let mut largest = 0u64;
    let mut bytes = 0u64;
    let mut entries = 0usize;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        // Temporary files and directories come and go while the tool works.
        let Some(list) = unless_gone(std::fs::read_dir(&dir))? else {
            continue;
        };
        for entry in list {
            let Some(entry) = unless_gone(entry)? else {
                continue;
            };
            // Of the link itself, never of what it points at.
            let Some(meta) = unless_gone(entry.metadata())? else {
                continue;
            };
            entries += 1;
            if entries > limits.entries {
                return Err(format!(
                    "the package has more than {} files",
                    limits.entries
                ));
            }
            if meta.is_dir() {
                pending.push(entry.path());
            } else {
                largest = largest.max(meta.len());
                bytes = bytes.saturating_add(meta.len());
            }
            if bytes > limits.total_bytes {
                return Err(format!(
                    "the package takes more than {} MiB",
                    limits.total_bytes / BYTES_PER_MIB
                ));
            }
        }
    }
    Ok(largest)
}

fn unless_gone<T>(result: std::io::Result<T>) -> Result<Option<T>, String> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not measure the package: {e}")),
    }
}

/// Reads a pipe to its end on its own thread, so the tool never waits for it.
/// Past [`MAX_OUTPUT_BYTES`] the pipe closes.
pub(super) fn read_in_background(pipe: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(MAX_OUTPUT_BYTES + 1).read_to_end(&mut text);
        }
        let _ = sender.send(text);
    });
    receiver
}

/// What [`read_in_background`] read.
pub(super) fn printed(pipe: &Receiver<Vec<u8>>, deadline: Instant) -> Result<Vec<u8>, String> {
    let text = receive(pipe, deadline)?;
    if text.len() as u64 > MAX_OUTPUT_BYTES {
        return Err("it printed too much".to_owned());
    }
    Ok(text)
}

/// What a thread sends, if it does before `deadline`.
pub(super) fn receive<T>(from: &Receiver<T>, deadline: Instant) -> Result<T, String> {
    let left = deadline.saturating_duration_since(Instant::now());
    from.recv_timeout(left).map_err(|_| too_slow())
}

fn too_slow() -> String {
    "it took too long".to_owned()
}

#[cfg(all(test, unix))]
#[path = "limits_tests.rs"]
mod tests;
