//! Hardened local Unix domain sockets for Ruvi plugins.
//!
//! Provides:
//! - Owner-only (`0700`) private directory creation with symlink rejection
//!   ([`ensure_private_dir`]).
//! - Long-path Unix socket [`check_path`], [`bind`], and [`connect`] using
//!   `/proc/self/fd` with `O_NOFOLLOW` on Linux so long `$XDG_DATA_HOME` or
//!   project paths do not hit `sun_path` limits.
//! - Stale socket detection and cleanup ([`cleanup_stale_socket`]).
//! - Owner-only (`0600`) socket file hardening ([`harden_socket`]).
//! - Cross-platform (Linux and macOS) same-UID peer verification
//!   ([`PeerVerifier`] and [`PeerCredentials`]) that still succeeds when a
//!   sandbox hides the connecting peer's process ID.

use std::error::Error;
use std::fmt;
use std::fs::{self, DirBuilder, Metadata, Permissions};
use std::io;
use std::os::unix::fs::{
    DirBuilderExt as _, FileTypeExt as _, MetadataExt as _, PermissionsExt as _,
};
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::Path;

use ::tokio::net;
use ::tokio::runtime::{Builder, Runtime};

/// Owner-only (`0700`) permissions enforced on private socket directories.
pub const PRIVATE_DIR_MODE: u32 = 0o700;
/// Owner-only (`0600`) permissions enforced on bound Unix socket files.
pub const SOCKET_MODE: u32 = 0o600;

/// Names the files this process has open, by file descriptor number.
#[cfg(target_os = "linux")]
const OPEN_FILES_DIR: &str = "/proc/self/fd";

/// Failure checking or removing an existing path before binding a Unix socket.
#[derive(Debug)]
pub enum StaleSocketError {
    /// Existing path at the socket location is not a Unix socket.
    NotASocket,
    /// Another live listener is already accepting connections on the socket.
    AlreadyInUse,
    /// Underlying OS I/O error.
    Io(io::Error),
}

impl fmt::Display for StaleSocketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotASocket => f.write_str("refusing to replace non-socket path"),
            Self::AlreadyInUse => f.write_str("socket is already active"),
            Self::Io(err) => err.fmt(f),
        }
    }
}

impl Error for StaleSocketError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::NotASocket | Self::AlreadyInUse => None,
        }
    }
}

impl From<io::Error> for StaleSocketError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Verified peer credentials obtained from the kernel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerCredentials {
    /// Effective user ID of the connecting peer.
    pub uid: u32,
    /// Effective group ID of the connecting peer.
    pub gid: u32,
    /// Process ID of the connecting peer, when exposed by the kernel or sandbox.
    pub pid: Option<i32>,
}

/// Accepts Unix socket peers belonging to one owner UID only.
///
/// The socket's `0600` permissions and `0700` parent directory already keep
/// other users out; verifying kernel peer credentials enforces the boundary
/// even if filesystem permissions are relaxed or ignored.
pub struct PeerVerifier {
    owner: u32,
    /// `tokio` reads peer credentials from its own streams, which require a
    /// runtime handle. It spawns no worker threads and runs no tasks.
    runtime: Runtime,
}

impl fmt::Debug for PeerVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PeerVerifier")
            .field("owner", &self.owner)
            .finish_non_exhaustive()
    }
}

impl PeerVerifier {
    /// Creates a verifier that accepts only peers whose UID matches `owner`.
    pub fn new(owner: u32) -> io::Result<Self> {
        let runtime = Builder::new_current_thread().enable_io().build()?;
        Ok(Self { owner, runtime })
    }

    /// The expected peer UID enforced by this verifier.
    #[must_use]
    pub fn owner(&self) -> u32 {
        self.owner
    }

    /// Verifies that the peer on `stream` has UID [`Self::owner`] and returns
    /// the blocking `stream` together with its kernel [`PeerCredentials`].
    ///
    /// Any error closes `stream`.
    pub fn verify(&self, stream: UnixStream) -> io::Result<(UnixStream, PeerCredentials)> {
        let _guard = self.runtime.enter();
        stream.set_nonblocking(true)?;
        let stream = net::UnixStream::from_std(stream)?;
        let cred = stream.peer_cred()?;
        let uid = cred.uid();
        if uid != self.owner {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("the peer has uid {uid}, not {}", self.owner),
            ));
        }
        let creds = PeerCredentials {
            uid,
            gid: cred.gid(),
            pid: cred.pid(),
        };
        let stream = stream.into_std()?;
        stream.set_nonblocking(false)?;
        Ok((stream, creds))
    }
}

/// Creates `dir` recursively if missing and enforces [`PRIVATE_DIR_MODE`]
/// (`0700`).
///
/// Refuses symlinks and non-directories with [`io::ErrorKind::InvalidInput`].
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => ensure_real_dir(dir, &meta)?,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let mut builder = DirBuilder::new();
            builder.recursive(true).mode(PRIVATE_DIR_MODE);
            builder.create(dir)?;
            let meta = fs::symlink_metadata(dir)?;
            ensure_real_dir(dir, &meta)?;
        }
        Err(err) => return Err(err),
    }
    fs::set_permissions(dir, Permissions::from_mode(PRIVATE_DIR_MODE))
}

fn ensure_real_dir(path: &Path, meta: &Metadata) -> io::Result<()> {
    let kind = meta.file_type();
    if kind.is_symlink() || !kind.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} must be a real directory", path.display()),
        ));
    }
    Ok(())
}

/// Fails when no Unix socket can be reached at `path` on this system, so that
/// callers can reject impossible paths before creating directories or files.
pub fn check_path(path: &Path) -> io::Result<()> {
    if fits(path) || fits_through_directory(path) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "the socket path `{}` is too long for this system ({} bytes)",
            path.display(),
            path.as_os_str().len()
        ),
    ))
}

/// Binds a Unix socket listener to `path`, whose parent directory must exist.
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    with_path_that_fits(path, |path| UnixListener::bind(path))
}

/// Connects to the Unix socket at `path`.
pub fn connect(path: &Path) -> io::Result<UnixStream> {
    with_path_that_fits(path, |path| UnixStream::connect(path))
}

/// Removes a stale Unix socket at `path` if one is present.
///
/// Returns `Ok(())` when `path` does not exist or when a dead socket is
/// removed. Rejects non-sockets (including symlinks) with
/// [`StaleSocketError::NotASocket`] and live listeners with
/// [`StaleSocketError::AlreadyInUse`].
pub fn cleanup_stale_socket(path: &Path) -> Result<(), StaleSocketError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(StaleSocketError::Io(err)),
    };
    if !meta.file_type().is_socket() {
        return Err(StaleSocketError::NotASocket);
    }
    if connect(path).is_ok() {
        return Err(StaleSocketError::AlreadyInUse);
    }
    fs::remove_file(path)?;
    Ok(())
}

/// Applies [`SOCKET_MODE`] (`0600`) to `socket` and returns its owner UID.
pub fn harden_socket(socket: &Path) -> io::Result<u32> {
    fs::set_permissions(socket, Permissions::from_mode(SOCKET_MODE))?;
    Ok(fs::symlink_metadata(socket)?.uid())
}

/// Whether the kernel accepts `path` directly as a Unix socket address.
fn fits(path: &Path) -> bool {
    SocketAddr::from_pathname(path).is_ok()
}

fn with_path_that_fits<T>(path: &Path, open: impl Fn(&Path) -> io::Result<T>) -> io::Result<T> {
    check_path(path)?;
    if fits(path) {
        return open(path);
    }
    through_directory(path, open)
}

#[cfg(target_os = "linux")]
fn fits_through_directory(path: &Path) -> bool {
    in_open_directory(i32::MAX, path).is_some_and(|short| fits(&short))
}

#[cfg(not(target_os = "linux"))]
fn fits_through_directory(_path: &Path) -> bool {
    false
}

/// The file `path` names, in its directory opened as file descriptor `dir`.
#[cfg(target_os = "linux")]
fn in_open_directory(dir: i32, path: &Path) -> Option<std::path::PathBuf> {
    let name = path.file_name()?;
    Some(Path::new(OPEN_FILES_DIR).join(dir.to_string()).join(name))
}

/// Runs `open` on `path` through its parent directory fd. A directory that is
/// a symlink is refused (`O_NOFOLLOW`), and swapping it afterward has no effect.
#[cfg(target_os = "linux")]
fn through_directory<T>(path: &Path, open: impl Fn(&Path) -> io::Result<T>) -> io::Result<T> {
    use std::os::fd::AsRawFd as _;

    use rustix::fs::{Mode, OFlags};

    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let dir = rustix::fs::open(parent, flags, Mode::empty())?;
    let short = in_open_directory(dir.as_raw_fd(), path).ok_or(io::ErrorKind::InvalidInput)?;
    open(&short)
}

/// Never reached: [`check_path`] refuses paths that do not fit.
#[cfg(not(target_os = "linux"))]
fn through_directory<T>(_path: &Path, _open: impl Fn(&Path) -> io::Result<T>) -> io::Result<T> {
    Err(io::ErrorKind::InvalidInput.into())
}

#[cfg(test)]
#[path = "unix_socket_tests.rs"]
mod tests;
