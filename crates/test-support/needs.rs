//! What a test needs from the machine, for tests that cannot run where it is
//! refused, such as the sandbox of a ruvi-harness agent. Not a crate: each
//! test target includes this file with `#[path]`.
//!
//! A need counts as missing only when the system answers "permission denied"
//! to a probe that runs no Ruvi code, or states the limit itself. Any other answer lets the test run, so a
//! real failure is never read as "cannot run here". CI must run every test, so
//! there a missing need fails instead.

use std::fs::File;
use std::io::{self, ErrorKind, Write as _};

/// Set by CI: a test that would be skipped fails instead.
const REQUIRE_ALL: &str = "RUVI_REQUIRE_ALL_TESTS";
/// Also means CI, should a workflow forget [`REQUIRE_ALL`].
const GITHUB_ACTIONS: &str = "GITHUB_ACTIONS";

/// One thing a sandbox may refuse.
#[derive(Clone, Copy, Debug)]
#[allow(
    dead_code,
    clippy::allow_attributes,
    reason = "each test target uses only some needs"
)]
pub enum Need {
    /// Open a new terminal.
    Terminal,
    /// Start another sandbox (`bubblewrap`) inside this one.
    NestedSandbox,
    /// Create a Unix socket, as `gpg-agent` also does.
    UnixSocket,
    /// Listen on localhost over TCP.
    LocalTcp,
    /// Run a program written to the temporary folder.
    RunFromTemp,
    /// Read what `/proc` says about another process.
    OtherProcesses,
    /// Write to `/dev/shm`, which Linux keeps apart from the disks.
    OtherDisk,
    /// Make a file of any size. Over the limit, the system ends the program.
    LargeFiles,
    /// See which files belong to root. In a sandbox without root, they seem to
    /// belong to nobody, and Ruvi rightly trusts none of them.
    RootOwner,
    /// Ask the systemd of the user for a control group.
    UserSystemd,
}

impl Need {
    fn describe(self) -> &'static str {
        match self {
            Need::Terminal => "a terminal",
            Need::NestedSandbox => "a sandbox inside this one",
            Need::UnixSocket => "Unix sockets",
            Need::LocalTcp => "TCP on localhost",
            Need::RunFromTemp => "running programs from the temporary folder",
            Need::OtherProcesses => "reading other processes in /proc",
            Need::OtherDisk => "a second file system",
            Need::LargeFiles => "large files",
            Need::RootOwner => "files that belong to root",
            Need::UserSystemd => "a systemd of the user",
        }
    }

    fn probe(self) -> io::Result<()> {
        match self {
            Need::Terminal => File::options()
                .read(true)
                .write(true)
                .open("/dev/ptmx")
                .map(drop),
            Need::NestedSandbox => File::open("/proc/sys/kernel/overflowuid").map(drop),
            Need::UnixSocket => unix_socket(),
            Need::LocalTcp => std::net::TcpListener::bind("127.0.0.1:0").map(drop),
            Need::RunFromTemp => run_from_temp(),
            Need::OtherProcesses => File::open("/proc/1/comm").map(drop),
            Need::OtherDisk => other_disk(),
            Need::LargeFiles => large_files(),
            Need::RootOwner => root_owner(),
            Need::UserSystemd => user_systemd(),
        }
    }
}

/// Whether tests that depend on machine capabilities must fail instead of
/// skipping.
#[must_use]
#[allow(
    dead_code,
    clippy::allow_attributes,
    reason = "each test target uses only some helpers"
)]
pub fn require_all() -> bool {
    std::env::var_os(REQUIRE_ALL).is_some() || std::env::var_os(GITHUB_ACTIONS).is_some()
}

/// `false`, after saying why, when this machine refuses one of `needs`.
///
/// # Panics
/// In CI or strict test runs, instead of returning `false`.
#[must_use]
pub fn available(needs: &[Need]) -> bool {
    let Some(need) = needs.iter().copied().find(|need| refused(*need)) else {
        return true;
    };
    let test = std::thread::current();
    let test = test.name().unwrap_or("a test");
    let why = need.describe();
    assert!(
        !require_all(),
        "CI must run every test, but {test} cannot get {why}"
    );
    // Written to the stream itself: libtest hides what `eprintln!` prints in a
    // test that passes.
    let _ = writeln!(io::stderr(), "skipped: {test}: no {why} here");
    false
}

fn refused(need: Need) -> bool {
    matches!(need.probe(), Err(e) if e.kind() == ErrorKind::PermissionDenied)
}

/// Reads the limit instead of trying it: going over it ends the test program.
#[cfg(target_os = "linux")]
fn large_files() -> io::Result<()> {
    let limits = std::fs::read_to_string("/proc/self/limits")?;
    let limit = limits
        .lines()
        .find_map(|line| line.strip_prefix("Max file size"));
    match limit.and_then(|line| line.split_whitespace().next()) {
        None | Some("unlimited") => Ok(()),
        Some(_) => Err(ErrorKind::PermissionDenied.into()),
    }
}

#[cfg(not(target_os = "linux"))]
#[allow(
    clippy::unnecessary_wraps,
    clippy::allow_attributes,
    reason = "the same signature as on Linux"
)]
fn large_files() -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn root_owner() -> io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    match std::fs::metadata("/usr")?.uid() {
        0 => Ok(()),
        _ => Err(ErrorKind::PermissionDenied.into()),
    }
}

#[cfg(not(unix))]
fn root_owner() -> io::Result<()> {
    Ok(())
}

/// It runs when it has its socket in the user's runtime folder.
fn user_systemd() -> io::Result<()> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from);
    let socket = folder.map(|folder| folder.join("systemd/private"));
    let found = socket.filter(|socket| socket.exists());
    found.map(drop).ok_or(ErrorKind::PermissionDenied.into())
}

#[cfg(target_os = "linux")]
fn other_disk() -> io::Result<()> {
    let path = std::path::Path::new("/dev/shm").join(probe_name("disk"));
    File::create_new(&path)?;
    std::fs::remove_file(&path)
}

#[cfg(not(target_os = "linux"))]
#[allow(
    clippy::unnecessary_wraps,
    clippy::allow_attributes,
    reason = "the same signature as on Linux"
)]
fn other_disk() -> io::Result<()> {
    Ok(())
}

/// Binds a socket with a short name in the current folder: a path in the
/// temporary folder can be too long for a socket, which would hide the answer.
#[cfg(unix)]
fn unix_socket() -> io::Result<()> {
    let name = probe_name("sock");
    let bound = std::os::unix::net::UnixListener::bind(&name).map(drop);
    let _ = std::fs::remove_file(&name);
    bound
}

#[cfg(not(unix))]
fn unix_socket() -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn run_from_temp() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let path = std::env::temp_dir().join(probe_name("sh"));
    std::fs::write(&path, "#!/bin/sh\n")?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
    let ran = std::process::Command::new(&path).status().map(drop);
    let _ = std::fs::remove_file(&path);
    ran
}

#[cfg(not(unix))]
fn run_from_temp() -> io::Result<()> {
    Ok(())
}

/// A file name no other probe of this or another test process takes.
#[cfg(unix)]
fn probe_name(kind: &str) -> String {
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!(".needs-{}-{count}.{kind}", std::process::id())
}
