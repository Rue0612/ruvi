//! Reads the copied image with the user's clipboard program, into a file that
//! only the user can read and that goes when Ruvi closes.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ruvi_core::sandbox::find_user_program;

use super::info::{self, Kind};

/// Longest a clipboard program may take before the editor gives up.
const PASTE_TIMEOUT: Duration = Duration::from_secs(2);
/// The programs start here, not in a project that isn't trusted.
const START_DIR: &str = "/";
/// Most bytes kept of what a program says went wrong.
const MAX_SAID_BYTES: u64 = 4096;
/// Most characters of it shown: one line of the screen.
const MAX_SAID_CHARS: usize = 160;
/// The package that brings each program Ruvi uses by default.
const PACKAGES: &[(&str, &str)] = &[("wl-paste", "wl-clipboard"), ("xclip", "xclip")];

/// The files this Ruvi pasted.
#[derive(Debug, Default)]
pub struct Pasted {
    dir: Option<PathBuf>,
    count: u64,
}

impl Pasted {
    /// Saves the copied image as a PNG and returns its path, or why not.
    pub fn save(&mut self, command: &[String], max_bytes: u64) -> Result<PathBuf, String> {
        let bytes = read_clipboard(command, max_bytes)?;
        self.count += 1;
        let name = format!("pasted-{}.png", self.count);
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

/// The PNG that `command` writes, of at most `max_bytes`, or why there is none.
fn read_clipboard(command: &[String], max_bytes: u64) -> Result<Vec<u8>, String> {
    let Some((program, args)) = command.split_first() else {
        return Err("pasting images is off (`[images] paste`)".to_owned());
    };
    let found = find_user_program(program).ok_or_else(|| not_found(program))?;
    let mut child = Command::new(found)
        .args(args)
        .current_dir(START_DIR)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("could not start `{program}`: {err}"))?;
    let deadline = Instant::now() + PASTE_TIMEOUT;
    let written = read_on_thread(child.stdout.take(), max_bytes + 1, Rest::Leave);
    let said = read_on_thread(child.stderr.take(), MAX_SAID_BYTES, Rest::Discard);
    let result = match written.recv_timeout(PASTE_TIMEOUT) {
        Ok(bytes) => png(bytes, max_bytes, || {
            let left = deadline.saturating_duration_since(Instant::now());
            let said = said.recv_timeout(left).unwrap_or_default();
            first_line(&said).map(|line| format!("`{program}` gave no image: {line}"))
        }),
        Err(_) => Err(format!(
            "`{program}` took longer than {} seconds",
            PASTE_TIMEOUT.as_secs()
        )),
    };
    // Also ends a program still writing past the limit.
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// `bytes` when they are a PNG of at most `max_bytes`, or why not. `said` is
/// what the program answered in place of an image.
fn png(
    bytes: Vec<u8>,
    max_bytes: u64,
    said: impl FnOnce() -> Option<String>,
) -> Result<Vec<u8>, String> {
    if bytes.len() as u64 > max_bytes {
        return Err("the copied image is too large (`[images] max_bytes`)".to_owned());
    }
    match info::parse(&bytes) {
        Some((Kind::Png, ..)) => Ok(bytes),
        Some((kind, ..)) => Err(format!(
            "the copied image is {}, and `[images] paste` must write PNG",
            kind.name()
        )),
        None => Err(said().unwrap_or_else(|| {
            if bytes.is_empty() {
                "there is no image copied".to_owned()
            } else {
                "what was copied is not an image".to_owned()
            }
        })),
    }
}

/// What to do with what a program writes past the limit.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rest {
    Leave,
    /// Read and dropped, so that a program with much to say still ends.
    Discard,
}

/// The first `most` bytes of `stream`. Read on a thread: a clipboard whose
/// owner hangs never ends.
fn read_on_thread(
    stream: Option<impl Read + Send + 'static>,
    most: u64,
    rest: Rest,
) -> mpsc::Receiver<Vec<u8>> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let Some(mut stream) = stream else {
            return;
        };
        let mut bytes = Vec::new();
        // What came before an error still counts.
        let _ = stream.by_ref().take(most).read_to_end(&mut bytes);
        let _ = send.send(bytes);
        if rest == Rest::Discard {
            let _ = io::copy(&mut stream, &mut io::sink());
        }
    });
    receive
}

/// The first line with text in it, cut to fit the screen.
fn first_line(said: &[u8]) -> Option<String> {
    let said = String::from_utf8_lossy(said);
    let line = said.lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut shown: String = line.chars().take(MAX_SAID_CHARS).collect();
    if shown.len() < line.len() {
        shown.push('…');
    }
    Some(shown)
}

fn not_found(program: &str) -> String {
    let name = Path::new(program).file_name();
    let package = PACKAGES
        .iter()
        .find(|(known, _)| name.is_some_and(|name| name == *known));
    match package {
        Some((_, package)) => format!(
            "`{program}` is not installed: get `{package}` from your system's package manager"
        ),
        None => format!("`{program}` was not found"),
    }
}

#[cfg(all(test, unix))]
#[path = "paste_tests.rs"]
mod tests;
