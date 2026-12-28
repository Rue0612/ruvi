//! The listener of [`SiteFilter`].

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use ruvi_core::site::Site;

use super::OnDenied;
use super::address::is_public;
use super::live::{LiveSites, OpenTunnel};
use super::request::{Refusal, read_connect};

const HTTPS_PORT: u16 = 443;
const SOCKET_MODE: u32 = 0o600;
/// Connections served at once; more are told to try again.
const MAX_CONNECTIONS: usize = 64;
/// Time a client has to send its whole request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a site may say nothing to a client that is done sending, before
/// the tunnel ends: the client may have left. Also how long a site may take
/// nothing of what it is sent, which hides whether the client is there.
#[cfg(not(test))]
const LAST_WORDS: Duration = Duration::from_secs(5 * 60);
#[cfg(test)]
const LAST_WORDS: Duration = Duration::from_millis(300);
const CONNECTED: &[u8] = b"HTTP/1.1 200 Connection Established\r\n\r\n";

/// Opens the connection to an allowed site.
pub(super) type Dial = Arc<dyn Fn(&Site) -> io::Result<TcpStream> + Send + Sync>;

struct Rules {
    sites: LiveSites,
    dial: Dial,
    on_denied: Option<OnDenied>,
}

impl Rules {
    fn denied(&self, target: &str) {
        tracing::warn!(target: "ruvi::site_filter", host = %target, "blocked site");
        if let Some(on_denied) = &self.on_denied {
            on_denied(target);
        }
    }
}

/// A running filter. Dropping it stops listening and removes the socket;
/// open tunnels end when either side closes.
#[derive(Debug)]
pub struct SiteFilter {
    socket: PathBuf,
    stopped: Arc<AtomicBool>,
}

impl SiteFilter {
    /// Listens on `socket`, in a directory only the user can enter, for the
    /// `sites` the user allowed, which may change while it runs.
    pub fn start(socket: &Path, sites: LiveSites) -> io::Result<Self> {
        Self::start_with_denial(socket, sites, None)
    }

    /// Like [`SiteFilter::start`], also invoking `on_denied` with the
    /// sanitized target whenever a request or tunnel is refused.
    pub fn start_with_denial(
        socket: &Path,
        sites: LiveSites,
        on_denied: Option<OnDenied>,
    ) -> io::Result<Self> {
        Self::with_dialer(socket, sites, Arc::new(dial_public), on_denied)
    }

    pub(super) fn with_dialer(
        socket: &Path,
        sites: LiveSites,
        dial: Dial,
        on_denied: Option<OnDenied>,
    ) -> io::Result<Self> {
        remove_socket(socket)?;
        let listener = UnixListener::bind(socket)?;
        std::fs::set_permissions(socket, std::fs::Permissions::from_mode(SOCKET_MODE))?;
        let stopped = Arc::new(AtomicBool::new(false));
        let rules = Arc::new(Rules {
            sites,
            dial,
            on_denied,
        });
        let stop = Arc::clone(&stopped);
        thread::Builder::new()
            .name("site-filter".to_owned())
            .spawn(move || accept(&listener, &stop, &rules))?;
        Ok(Self {
            socket: socket.to_path_buf(),
            stopped,
        })
    }
}

impl Drop for SiteFilter {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // Wakes the accept loop so that it sees the flag.
        let _ = UnixStream::connect(&self.socket);
        let _ = remove_socket(&self.socket);
    }
}

/// Removes a socket left behind; anything else at `path` is kept.
fn remove_socket(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(found) if found.file_type().is_socket() => std::fs::remove_file(path),
        Ok(_) => Err(io::Error::from(io::ErrorKind::AlreadyExists)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn accept(listener: &UnixListener, stopped: &AtomicBool, rules: &Arc<Rules>) {
    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        if stopped.load(Ordering::Acquire) {
            break;
        }
        let Ok(client) = stream else {
            tracing::warn!("site filter stopped: cannot accept connections");
            break;
        };
        let place = Place::take(&open);
        if place.taken > MAX_CONNECTIONS {
            // Here, not in a thread of its own: this has a time limit, and
            // a crowd must not start threads without end.
            refuse(client, "503 Service Unavailable");
            continue;
        }
        let rules = Arc::clone(rules);
        // Without a thread, the connection closes.
        let _ = thread::Builder::new().spawn(move || {
            let _place = place;
            serve(client, &rules);
        });
    }
}

/// One of the connections served at once, given back when dropped, also by a
/// thread that panics.
struct Place {
    open: Arc<AtomicUsize>,
    /// How many are taken, with this one.
    taken: usize,
}

impl Place {
    fn take(open: &Arc<AtomicUsize>) -> Self {
        Self {
            open: Arc::clone(open),
            taken: open.fetch_add(1, Ordering::AcqRel) + 1,
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::AcqRel);
    }
}

fn serve(mut client: UnixStream, rules: &Rules) {
    let mut request = Timed {
        stream: &client,
        end: Instant::now() + REQUEST_TIMEOUT,
    };
    let request = match read_connect(&mut request, || rules.sites.allowed()) {
        Ok(request) => request,
        Err(Refusal::Denied(target)) => {
            rules.denied(&target);
            return refuse(client, "403 Forbidden");
        }
        Err(Refusal::Malformed) => return refuse(client, "400 Bad Request"),
    };
    let Ok(mut site) = (rules.dial)(&request.site) else {
        return refuse(client, "502 Bad Gateway");
    };
    let Some(_open) = track(&client, &site, &request.site, &rules.sites) else {
        rules.denied(request.site.as_str());
        return refuse(client, "403 Forbidden");
    };
    // A tunnel may stay quiet for long: its time limit is only for a client
    // that is done.
    let ready = client.set_read_timeout(None).is_ok()
        && site.set_read_timeout(Some(LAST_WORDS)).is_ok()
        && site.set_write_timeout(Some(LAST_WORDS)).is_ok()
        && client.write_all(CONNECTED).is_ok()
        && site.write_all(&request.early).is_ok();
    if ready {
        tunnel(&client, &site);
    }
}

/// Lets `sites` end this tunnel when `name` leaves the list.
fn track(
    client: &UnixStream,
    site: &TcpStream,
    name: &Site,
    sites: &LiveSites,
) -> Option<OpenTunnel> {
    let (client, site) = (client.try_clone().ok()?, site.try_clone().ok()?);
    let close = move || {
        let _ = client.shutdown(Shutdown::Both);
        let _ = site.shutdown(Shutdown::Both);
    };
    sites.open_tunnel(name, Box::new(close))
}

/// Copies both ways until both sides are done sending, or the client is and
/// the site stays quiet for [`LAST_WORDS`].
fn tunnel(client: &UnixStream, site: &TcpStream) {
    let client_done = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ = io::copy(&mut &*client, &mut &*site);
            let _ = site.shutdown(Shutdown::Write);
            client_done.store(true, Ordering::Release);
        });
        let mut from_site = WhileWanted {
            site,
            client_done: &client_done,
        };
        let _ = io::copy(&mut from_site, &mut &*client);
        let _ = client.shutdown(Shutdown::Write);
    });
}

/// Reads from a site for as long as somebody may listen.
struct WhileWanted<'a> {
    site: &'a TcpStream,
    client_done: &'a AtomicBool,
}

impl Read for WhileWanted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            // Looked at first: a client that is done only now gets the whole
            // time again.
            let done = self.client_done.load(Ordering::Acquire);
            match (&mut &*self.site).read(buf) {
                Err(error) if is_timeout(&error) && !done => {}
                read => return read,
            }
        }
    }
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

fn refuse(mut client: UnixStream, status: &str) {
    let reply = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = client.write_all(reply.as_bytes());
    // Unread bytes would turn the close into a reset that loses the reply.
    let _ = client.shutdown(Shutdown::Write);
    let mut rest = Timed {
        stream: &client,
        end: Instant::now() + Duration::from_millis(100),
    };
    let _ = io::copy(&mut (&mut rest).take(64 * 1024), &mut io::sink());
}

/// Reads from a stream until a point in time, however slowly it sends.
struct Timed<'a> {
    stream: &'a UnixStream,
    end: Instant,
}

impl Read for Timed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

/// Connects to a public address of `site` on port 443. The address checked is
/// the one connected to, so a second DNS answer can't redirect the tunnel.
fn dial_public(site: &Site) -> io::Result<TcpStream> {
    let mut last = io::Error::from(io::ErrorKind::AddrNotAvailable);
    for address in (site.as_str(), HTTPS_PORT).to_socket_addrs()? {
        if !is_public(address.ip()) {
            continue;
        }
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
