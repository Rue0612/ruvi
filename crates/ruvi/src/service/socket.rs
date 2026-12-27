//! Whether a service runs: whether somebody listens on its socket.

use std::path::Path;

/// Whether a program listens on the socket at `path`. Never waits: a program
/// too busy to take the connection listens too.
///
/// # Errors
/// When the system can't tell, such as for a path too long for a socket.
#[cfg(unix)]
pub(super) fn answers(path: &Path) -> Result<bool, String> {
    use rustix::io::{Errno, FdFlags, fcntl_setfd, ioctl_fionbio};
    use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, connect, socket};

    let result = SocketAddrUnix::new(path).and_then(|address| {
        let socket = socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
        fcntl_setfd(&socket, FdFlags::CLOEXEC)?;
        ioctl_fionbio(&socket, true)?;
        connect(&socket, &address)
    });
    match result {
        Ok(()) | Err(Errno::AGAIN | Errno::INPROGRESS) => Ok(true),
        // No file, a socket somebody left, or not a socket.
        Err(Errno::NOENT | Errno::CONNREFUSED | Errno::NOTSOCK) => Ok(false),
        Err(err) => Err(format!("cannot reach {}: {err}", path.display())),
    }
}

#[cfg(not(unix))]
pub(super) fn answers(_path: &Path) -> Result<bool, String> {
    Err("services are not available on this system".to_owned())
}
