//! Downloads shared by packages that ship prebuilt files (language servers
//! and external plugins): fetching over HTTPS, checking SHA-256 checksums
//! and running `gzip` and `cargo`, always without a shell.

use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Output, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::limits::{printed, read_in_background, receive, wait_within};
use crate::sandbox::system_command;

/// Largest file a download or a `.gz` may produce. The largest package today
/// is about 120 MB.
pub(super) const MAX_FILE_BYTES: u64 = 512 * BYTES_PER_MIB;
pub(super) const BYTES_PER_MIB: u64 = 1024 * 1024;
/// Seconds curl waits for a connection.
const CONNECT_TIMEOUT_SECS: &str = "30";
/// curl and git give up below this speed for [`STALL_SECS`].
pub(super) const STALL_BYTES_PER_SEC: &str = "1024";
pub(super) const STALL_SECS: &str = "60";
/// Seconds one download may take in total.
const MAX_DOWNLOAD_SECS: &str = "3600";
/// How long a program may take to write one file. A little more than curl
/// gives itself, so that its own error is the one shown.
const MAX_RUN_TIME: Duration = Duration::from_secs(3660);

/// Runs `program` in `dir`, for tools that obey files of the folder they start in
/// (rustup's `cargo` reads `rust-toolchain.toml`): the open folder is not
/// trusted.
pub(super) fn run_in(dir: &Path, program: &str, args: &[&OsStr]) -> Result<(), String> {
    let output = system_command(program)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| start_error(program, &e))?;
    check(program, &output)
}

/// Runs `program` and writes what it prints to the new file `dest`, stopping
/// it past [`MAX_FILE_BYTES`] or [`MAX_RUN_TIME`].
pub(super) fn run_to_file(program: &str, args: &[&OsStr], dest: &Path) -> Result<(), String> {
    run_capped(program, args, dest, (MAX_FILE_BYTES, MAX_RUN_TIME))
}

fn run_capped(
    program: &str,
    args: &[&OsStr],
    dest: &Path,
    (max, time): (u64, Duration),
) -> Result<(), String> {
    let file = File::create(dest).map_err(|e| e.to_string())?;
    let mut child = system_command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| start_error(program, &e))?;
    let finished = copy_within(&mut child, file, max, Instant::now() + time);
    if finished.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_file(dest);
    }
    check(
        program,
        &finished.map_err(|e| format!("{program} stopped: {e}"))?,
    )
}

/// Copies what `child` prints to `file` until it ends. Its errors are read at
/// the same time: it would wait for ever on a full pipe.
fn copy_within(
    child: &mut Child,
    mut file: File,
    max: u64,
    deadline: Instant,
) -> Result<Output, String> {
    let errors = read_in_background(child.stderr.take());
    let stdout = child.stdout.take();
    let (say, copied) = channel();
    std::thread::spawn(move || {
        let bytes = stdout.map_or(Ok(0), |out| {
            std::io::copy(&mut out.take(max + 1), &mut file)
        });
        // Before anyone may run it: a file open for writing can't be run.
        drop(file);
        // Nobody waits for it after the deadline.
        let _ = say.send(bytes);
    });
    if receive(&copied, deadline)?.map_err(|e| e.to_string())? > max {
        return Err(format!(
            "the file is larger than {} MiB",
            max / BYTES_PER_MIB
        ));
    }
    Ok(Output {
        status: wait_within(child, deadline, || Ok(()))?,
        stdout: Vec::new(),
        stderr: printed(&errors, deadline)?,
    })
}

pub(super) fn start_error(program: &str, e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        format!("`{program}` is not installed (it is needed to install packages)")
    } else {
        format!("could not run {program}: {e}")
    }
}

pub(super) fn check(program: &str, output: &Output) -> Result<(), String> {
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

pub(super) fn fetch(url: &str, dest: &Path) -> Result<(), String> {
    if let Some(local) = url.strip_prefix("file://") {
        return std::fs::copy(local, dest)
            .map(|_| ())
            .map_err(|e| format!("{url}: {e}"));
    }
    let args = [
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        CONNECT_TIMEOUT_SECS,
        "--speed-limit",
        STALL_BYTES_PER_SEC,
        "--speed-time",
        STALL_SECS,
        "--max-time",
        MAX_DOWNLOAD_SECS,
        "--",
        url,
    ];
    run_to_file("curl", &args.map(OsStr::new), dest)
}

/// Lowercase hex SHA-256 of a file, as used in [`super::servers::Download::sha256`].
///
/// # Errors
/// Fails if the file cannot be read.
pub fn sha256_file(file: &Path) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut reader = std::fs::File::open(file)?;
    // sha2 0.11 no longer implements `io::Write`; feed it in chunks instead.
    #[expect(clippy::large_stack_arrays, reason = "one 64 KiB buffer, no recursion")]
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

pub(super) fn verify_sha256(file: &Path, expected: &str) -> Result<(), String> {
    let actual = sha256_file(file).map_err(|e| e.to_string())?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "checksum mismatch: expected {expected}, got {actual}"
        ))
    }
}

#[cfg(unix)]
pub(super) fn make_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)?.permissions();
    perms.set_mode((perms.mode() & !0o022) | 0o755);
    std::fs::set_permissions(path, perms)
}

#[cfg(not(unix))]
pub(super) fn make_executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "download_tests.rs"]
mod tests;
