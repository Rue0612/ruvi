//! The sockets of one service: who comes, and how the service gets them.

use std::fs::Permissions;
use std::io::{self, ErrorKind};
use std::os::fd::AsFd as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use rustix::net::{Shutdown, shutdown};
use ruvi_plugin_sdk::services::{Lines, ServiceEvent, send_line};

use super::peer::Guests;
use super::server::note;

const SOCKET_MODE: u32 = 0o600;
/// Connections taken at once, before anything else is looked at.
const MAX_ARRIVALS: usize = 16;
/// How long it takes no connection after the system refused one.
const PAUSE: Duration = Duration::from_millis(100);

/// Listens at `path`, for this user alone, in place of what an earlier process
/// left there.
pub(super) fn listen(path: &Path) -> io::Result<UnixListener> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, Permissions::from_mode(SOCKET_MODE))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Gives `window` to the service. One that a slow service has no room for is
/// closed.
///
/// # Errors
/// When the service doesn't listen any more.
pub(super) fn hand_over(by: &Lines, window: &UnixStream) -> io::Result<()> {
    match send_line(by.stream(), &ServiceEvent::Connection, &[window.as_fd()]) {
        Err(err) if err.kind() == ErrorKind::WouldBlock => Ok(()),
        done => done,
    }
}

/// The connections of `guests` that wait at `listener`, and nobody else can
/// connect from here on: whoever has a deleted socket open could go on for ever.
pub(super) fn last_arrivals(listener: &UnixListener, guests: Guests) -> Vec<UnixStream> {
    if let Err(err) = shutdown(listener, Shutdown::Read) {
        note(&format!("cannot close a socket: {err}"));
        return Vec::new();
    }
    let accepted = std::iter::from_fn(|| listener.accept().ok());
    accepted
        .map(|(stream, _)| stream)
        .filter(|stream| guests.has(stream))
        .collect()
}

/// The connections of `guests` among the next that wait at `listener`. All
/// others are closed, and count too: a crowd must not keep this thread here.
pub(super) fn arrivals(listener: &UnixListener, guests: Option<Guests>) -> Vec<UnixStream> {
    let mut arrived = Vec::new();
    for _ in 0..MAX_ARRIVALS {
        match listener.accept() {
            Ok((stream, _)) => {
                if guests.is_some_and(|guests| guests.has(&stream)) {
                    arrived.push(stream);
                }
            }
            Err(err) => {
                // Without this pause it would be asked again at once.
                if !matches!(
                    err.kind(),
                    ErrorKind::WouldBlock | ErrorKind::ConnectionAborted
                ) {
                    note(&format!("cannot take a connection: {err}"));
                    std::thread::sleep(PAUSE);
                }
                break;
            }
        }
    }
    arrived
}
