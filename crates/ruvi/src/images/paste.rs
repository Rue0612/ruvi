//! Reads the copied image with the user's clipboard program, into a file that
//! only the user can read and that goes when Ruvi closes.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::info::{self, Kind};

/// Longest a clipboard program may take before the editor gives up.
const PASTE_TIMEOUT: Duration = Duration::from_secs(2);
/// The programs start here, not in a project that isn't trusted.
const START_DIR: &str = "/";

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
        if !matches!(info::parse(&bytes), Some((Kind::Png, ..))) {
            return Err("there is no image copied".to_owned());
        }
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
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("could not start `{program}`, install it first: {err}"))?;
    let (send, receive) = mpsc::channel();
    let stdout = child.stdout.take();
    // Read on a thread: a clipboard whose owner hangs never ends.
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.map(|out| out.take(max_bytes + 1).read_to_end(&mut bytes));
        let _ = send.send(matches!(read, Some(Ok(_))).then_some(bytes));
    });
    let bytes = receive.recv_timeout(PASTE_TIMEOUT);
    // Also ends a program still writing past the limit.
    let _ = child.kill();
    let _ = child.wait();
    match bytes {
        Ok(Some(bytes)) if bytes.len() as u64 > max_bytes => {
            Err("the copied image is too large (`[images] max_bytes`)".to_owned())
        }
        Ok(Some(bytes)) => Ok(bytes),
        _ => Err(format!("`{program}` gave no image")),
    }
}

#[cfg(all(test, unix))]
#[path = "paste_tests.rs"]
mod tests;
