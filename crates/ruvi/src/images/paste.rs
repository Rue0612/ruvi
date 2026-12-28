//! Reads the copied image with the user's clipboard program, into a file that
//! only the user can read and that goes when Ruvi closes.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::info;

/// Longest a clipboard program may take before the editor gives up.
const PASTE_TIMEOUT: Duration = Duration::from_secs(2);
/// Poll step when waiting for a clipboard program to exit after closing stdout.
const EXIT_POLL: Duration = Duration::from_millis(10);
/// Most stderr bytes captured from a failing clipboard program.
const MAX_STDERR_BYTES: u64 = 4096;
/// Most characters of stderr shown in a single-line error message.
const MAX_STDERR_CHARS: usize = 200;
/// The programs start here, not in a project that isn't trusted.
const START_DIR: &str = "/";

/// The files this Ruvi pasted.
#[derive(Debug, Default)]
pub struct Pasted {
    dir: Option<PathBuf>,
    count: u64,
}

impl Pasted {
    /// Saves the copied image (PNG, JPEG, GIF or WebP) with a matching
    /// extension and returns its path, or why not.
    pub fn save(&mut self, command: &[String], max_bytes: u64) -> Result<PathBuf, String> {
        let bytes = read_clipboard(command, max_bytes)?;
        let Some((kind, ..)) = info::parse(&bytes) else {
            return Err("there is no image copied".to_owned());
        };
        self.count += 1;
        let name = format!("pasted-{}.{}", self.count, kind.extension());
        let path = self
            .dir()
            .map_err(|err| format!("cannot keep the image: {err}"))?
            .join(name);
        write_private(&path, &bytes).map_err(|err| format!("cannot keep the image: {err}"))?;
        Ok(path)
    }

    /// A new directory of its own, private to the user, in the user's runtime
    /// directory when there is one. Creating it fails if anyone made it first.
    fn dir(&mut self) -> io::Result<&Path> {
        if let Some(ref dir) = self.dir {
            return Ok(dir);
        }
        let base =
            std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = base.join(format!("ruvi-images-{}-{stamp}", std::process::id()));
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        Ok(self.dir.insert(dir))
    }
}

impl Drop for Pasted {
    fn drop(&mut self) {
        if let Some(dir) = &self.dir {
            // Nothing to tell anyone while Ruvi closes.
            let _ = fs::remove_dir_all(dir);
        }
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file: File = options.open(path)?;
    file.write_all(bytes)
}

/// What `command` writes, at most `max_bytes` of it.
fn read_clipboard(command: &[String], max_bytes: u64) -> Result<Vec<u8>, String> {
    let Some((program, args)) = command.split_first() else {
        return Err("pasting images is off (`[images] paste`)".to_owned());
    };
    let mut child = Command::new(program)
        .args(args)
        .current_dir(START_DIR)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("could not start `{program}`, install it first: {err}"))?;
    let deadline = Instant::now() + PASTE_TIMEOUT;
    let stdout_rx = spawn_bounded_reader(child.stdout.take(), max_bytes + 1);
    let stderr_rx = spawn_bounded_reader(child.stderr.take(), MAX_STDERR_BYTES);

    let stdout = stdout_rx.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    match stdout {
        Ok(Some(bytes)) if bytes.len() as u64 > max_bytes => {
            kill_and_wait(&mut child);
            Err("the copied image is too large (`[images] max_bytes`)".to_owned())
        }
        Ok(Some(bytes)) => {
            let Some(status) = wait_until(&mut child, deadline) else {
                kill_and_wait(&mut child);
                return Err(format!("`{program}` timed out"));
            };
            let stderr = stderr_rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()
                .flatten()
                .unwrap_or_default();
            if !status.success() {
                return Err(format_command_error(program, status, &stderr));
            }
            Ok(bytes)
        }
        Ok(None) => {
            kill_and_wait(&mut child);
            Err(format!("`{program}` gave no image"))
        }
        Err(_) => {
            kill_and_wait(&mut child);
            Err(format!("`{program}` timed out"))
        }
    }
}

/// Reads at most `limit` bytes from a child stream on a background thread.
fn spawn_bounded_reader<R: Read + Send + 'static>(
    stream: Option<R>,
    limit: u64,
) -> mpsc::Receiver<Option<Vec<u8>>> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stream.map(|s| s.take(limit).read_to_end(&mut bytes));
        let _ = send.send(matches!(read, Some(Ok(_))).then_some(bytes));
    });
    receive
}

/// Waits for `child` to exit before `deadline`, returning `None` on timeout.
fn wait_until(child: &mut Child, deadline: Instant) -> Option<ExitStatus> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return None;
                }
                thread::sleep(remaining.min(EXIT_POLL));
            }
            Err(_) => return None,
        }
    }
}

fn kill_and_wait(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn format_command_error(program: &str, status: ExitStatus, stderr: &[u8]) -> String {
    let status_text = status
        .code()
        .map_or_else(|| status.to_string(), |code| format!("exit {code}"));
    let text = String::from_utf8_lossy(stderr);
    let summary: String = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if summary.is_empty() {
        format!("`{program}` failed ({status_text})")
    } else {
        let shown: String = summary.chars().take(MAX_STDERR_CHARS).collect();
        format!("`{program}` failed ({status_text}): {shown}")
    }
}

#[cfg(all(test, unix))]
#[path = "paste_tests.rs"]
mod tests;
