//! Downloads shared by packages that ship prebuilt files (language servers
//! and external plugins): fetching over HTTPS, checking SHA-256 checksums
//! and running the small unpacking tools, always without a shell.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

pub(super) fn run(program: &str, args: &[&OsStr], stdout: Option<&Path>) -> Result<(), String> {
    run_in(Path::new("."), program, args, stdout)
}

/// [`run`] in `dir`, for tools that obey files of the folder they start in
/// (rustup's `cargo` reads `rust-toolchain.toml`): the open folder is not
/// trusted.
pub(super) fn run_in(
    dir: &Path,
    program: &str,
    args: &[&OsStr],
    stdout: Option<&Path>,
) -> Result<(), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(path) = stdout {
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        cmd.stdout(file);
    } else {
        cmd.stdout(Stdio::null());
    }
    let output = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            format!("`{program}` is not installed (it is needed to install packages)")
        } else {
            format!("could not run {program}: {e}")
        }
    })?;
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
    run(
        "curl",
        &[
            OsStr::new("--fail"),
            OsStr::new("--silent"),
            OsStr::new("--show-error"),
            OsStr::new("--location"),
            OsStr::new("--proto"),
            OsStr::new("=https"),
            OsStr::new("--proto-redir"),
            OsStr::new("=https"),
            OsStr::new("--output"),
            dest.as_os_str(),
            OsStr::new("--"),
            OsStr::new(url),
        ],
        None,
    )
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
        let n = std::io::Read::read(&mut reader, &mut buf)?;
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
    perms.set_mode(perms.mode() | 0o755);
    std::fs::set_permissions(path, perms)
}

#[cfg(not(unix))]
pub(super) fn make_executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}
