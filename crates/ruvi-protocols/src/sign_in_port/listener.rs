//! The listener of [`SignInPorts`].

use std::io::{self, ErrorKind, PipeReader, PipeWriter, Read as _, Write as _};
use std::net::{Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::net::{Shutdown as Stop, shutdown};
use ruvi_plugin_sdk::services::{Lines, SignInAnswer, SignInListen, send_line};

use super::request::{answer, check};
use crate::http_head::{HEAD_END, find_end};
use crate::site_filter::LiveSites;

/// Browser connections at once. One more closes the oldest.
const MAX_GUESTS: usize = 16;
const READ_LEN: usize = 4 * 1024;
/// Largest request head. A browser sends the cookies of every program on
/// `localhost` along.
const MAX_HEAD_LEN: usize = 64 * 1024;
/// How often an open port looks whether the service still has a site.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// What a service reads when it may not sign in anywhere.
const MAY_NOT: &str = "a sign-in needs `open-links` in the plugin's `allow` and a site in \
    `sites`, in config.toml";
const PAGE: &str = include_str!("page.html");
/// The page runs and loads nothing, and the address, which has the code, goes
/// nowhere else.
const PAGE_HEADERS: &str = "Content-Type: text/html; charset=utf-8\r\n\
    Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'\r\n\
    Referrer-Policy: no-referrer\r\nCache-Control: no-store\r\n";

/// How long things may take.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// The port, from when it opens.
    open: Duration,
    /// A browser, to send its request.
    request: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            open: Duration::from_secs(10 * 60),
            request: Duration::from_secs(10),
        }
    }
}

#[derive(Debug)]
struct State {
    taken: bool,
    /// Closes the port when dropped. `None` after [`SignInPorts::close`].
    open: Option<PipeWriter>,
}

/// The sign-in port of one service, which has one at a time.
#[derive(Debug)]
pub struct SignInPorts {
    state: Mutex<State>,
    freed: Condvar,
    closing: PipeReader,
    may_open: bool,
    sites: LiveSites,
    limits: Limits,
}

impl SignInPorts {
    /// For one service. It opens a port only when it `may_open` one and while
    /// `sites` has any.
    ///
    /// # Errors
    /// When the system has no more open files to give.
    pub fn new(may_open: bool, sites: LiveSites) -> io::Result<Self> {
        Self::with_limits(may_open, sites, Limits::default())
    }

    fn with_limits(may_open: bool, sites: LiveSites, limits: Limits) -> io::Result<Self> {
        let (closing, open) = io::pipe()?;
        Ok(Self {
            state: Mutex::new(State {
                taken: false,
                open: Some(open),
            }),
            freed: Condvar::new(),
            closing,
            may_open,
            sites,
            limits,
        })
    }

    /// Serves the connection of `lines`, whose first line was `asked`, until
    /// the port closes. Blocks: each connection needs a thread.
    ///
    /// # Errors
    /// When the service can't be answered or the system fails. The port is
    /// closed then too.
    pub fn serve(&self, lines: &Lines, asked: &SignInListen) -> io::Result<()> {
        let service = lines.stream();
        // A service that doesn't read holds up nobody.
        service.set_nonblocking(true)?;
        let say = |answer: &SignInAnswer| send_line(service, answer, &[]);
        let opened = check(asked).and_then(|()| {
            let place = self.enter()?;
            let listeners = listen(asked.port)
                .map_err(|error| format!("cannot open port {}: {error}", asked.port))?;
            Ok((place, listeners))
        });
        let (_place, listeners) = match opened {
            Ok(opened) => opened,
            Err(reason) => return say(&SignInAnswer::Refused { reason }),
        };
        say(&SignInAnswer::Listening {})?;
        let end = Instant::now() + self.limits.open;
        let mut guests = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || !self.may_open() {
                return Ok(());
            }
            let ready = wait(
                [service.as_fd(), self.closing.as_fd()],
                &listeners.0,
                &guests,
                left.min(LOOK_EVERY),
            )?;
            // The service has nothing more to say, so any word ends it too.
            if ready.is_over {
                return Ok(());
            }
            guests = hear(guests, &ready.guests, asked, &say)?;
            for listener in &listeners.0 {
                welcome(listener, &mut guests, self.limits.request)?;
            }
        }
    }

    /// Closes the port, waits until it is, and opens no more.
    pub fn close(&self) {
        let mut state = self.lock();
        state.open = None;
        while state.taken {
            state = self
                .freed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn enter(&self) -> Result<Place<'_>, String> {
        if !self.may_open() {
            return Err(MAY_NOT.to_owned());
        }
        let mut state = self.lock();
        if state.open.is_none() {
            return Err("Ruvi is ending this service".to_owned());
        }
        if state.taken {
            return Err("this service already has a sign-in port open".to_owned());
        }
        state.taken = true;
        Ok(Place(self))
    }

    fn may_open(&self) -> bool {
        self.may_open && !self.sites.allowed().is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Nothing here can leave the state half changed.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for SignInPorts {
    fn drop(&mut self) {
        self.close();
    }
}

/// The one port that a service may have.
struct Place<'a>(&'a SignInPorts);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.lock().taken = false;
        self.0.freed.notify_all();
    }
}

/// A browser that hasn't sent its whole request.
struct Guest {
    stream: TcpStream,
    until: Instant,
    read: Vec<u8>,
}

/// The listeners of one port, which stops answering when they are dropped.
struct Listeners(Vec<TcpListener>);

impl Drop for Listeners {
    fn drop(&mut self) {
        for listener in &self.0 {
            // Why: closing alone isn't enough. A program that another thread
            // is starting holds a copy of the listener until it has started,
            // and the port would answer until then. A failure leaves only the
            // close, and there is nobody to tell.
            let _ = shutdown(listener, Stop::Both);
        }
    }
}

/// Listens on `port` of this computer alone. `localhost` may be either
/// address, so a program that has one of them keeps the port.
fn listen(port: u16) -> io::Result<Listeners> {
    let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let mut listeners = Listeners(vec![v4]);
    match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
        Ok(v6) => listeners.0.push(v6),
        Err(error) if has_no_ipv6(&error) => {}
        Err(error) => return Err(error),
    }
    for listener in &listeners.0 {
        listener.set_nonblocking(true)?;
    }
    Ok(listeners)
}

/// Whether `error` says that this computer has no IPv6. After any other, a
/// program could have the port that Ruvi doesn't.
fn has_no_ipv6(error: &io::Error) -> bool {
    error.kind() == ErrorKind::AddrNotAvailable
        || error.raw_os_error() == Some(Errno::AFNOSUPPORT.raw_os_error())
}

struct Ready {
    is_over: bool,
    guests: Vec<bool>,
}

/// Waits until something happens, a guest's time is up or `left` passes.
fn wait(
    ends: [BorrowedFd<'_>; 2],
    listeners: &[TcpListener],
    guests: &[Guest],
    left: Duration,
) -> io::Result<Ready> {
    let now = Instant::now();
    let guest = guests
        .iter()
        .map(|g| g.until.saturating_duration_since(now));
    let left = guest.fold(left, Duration::min);
    let left = Timespec::try_from(left).map_err(io::Error::other)?;
    let mut fds: Vec<_> = ends
        .iter()
        .map(|end| PollFd::from_borrowed_fd(*end, PollFlags::IN))
        .collect();
    fds.extend(guests.iter().map(|g| PollFd::new(&g.stream, PollFlags::IN)));
    fds.extend(listeners.iter().map(|l| PollFd::new(l, PollFlags::IN)));
    match poll(&mut fds, Some(&left)) {
        Ok(_) | Err(Errno::INTR) => {}
        Err(error) => return Err(error.into()),
    }
    let mut ready = fds.iter().map(|fd| !fd.revents().is_empty());
    let is_over = ready.by_ref().take(ends.len()).any(|end| end);
    Ok(Ready {
        is_over,
        guests: ready.take(guests.len()).collect(),
    })
}

/// Takes the browsers that wait, some at a time.
fn welcome(listener: &TcpListener, guests: &mut Vec<Guest>, limit: Duration) -> io::Result<()> {
    for _ in 0..MAX_GUESTS {
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
            // One browser that went away again.
            Err(error) if error.kind() == ErrorKind::ConnectionAborted => continue,
            Err(error) => return Err(error),
        };
        stream.set_nonblocking(true)?;
        if guests.len() >= MAX_GUESTS {
            guests.remove(0);
        }
        guests.push(Guest {
            stream,
            until: Instant::now() + limit,
            read: Vec::new(),
        });
    }
    Ok(())
}

/// Reads what the `ready` guests sent, passes the answer on with `say`, and
/// returns the guests that aren't done.
fn hear(
    guests: Vec<Guest>,
    ready: &[bool],
    asked: &SignInListen,
    say: &impl Fn(&SignInAnswer) -> io::Result<()>,
) -> io::Result<Vec<Guest>> {
    let now = Instant::now();
    let mut kept = Vec::with_capacity(guests.len());
    for (mut guest, ready) in guests.into_iter().zip(ready) {
        if *ready {
            match guest.read() {
                Heard::Gone => continue,
                Heard::Part => {}
                Heard::Head(end) => {
                    let taken = match answer(&guest.read[..end], asked) {
                        Some(target) => pass_on(target, say)?,
                        None => false,
                    };
                    guest.reply(taken);
                    continue;
                }
            }
        }
        if guest.until > now {
            kept.push(guest);
        }
    }
    Ok(kept)
}

/// Passes `target` on, and returns whether the service has room for it: a page
/// can send one after the other. The socket takes a line of this size whole or
/// not at all.
fn pass_on(target: String, say: &impl Fn(&SignInAnswer) -> io::Result<()>) -> io::Result<bool> {
    match say(&SignInAnswer::Answer { target }) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(false),
        Err(error) => Err(error),
    }
}

enum Heard {
    /// It closed, failed or said too much.
    Gone,
    /// More is to come.
    Part,
    /// The whole head, which ends here.
    Head(usize),
}

impl Guest {
    fn read(&mut self) -> Heard {
        let mut chunk = [0; READ_LEN];
        loop {
            let searched = self.read.len().saturating_sub(HEAD_END.len() - 1);
            match self.stream.read(&mut chunk) {
                Ok(0) => return Heard::Gone,
                Ok(count) => self.read.extend_from_slice(&chunk[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Heard::Part,
                Err(_) => return Heard::Gone,
            }
            match find_end(&self.read[searched..]).map(|end| searched + end) {
                Some(end) if end <= MAX_HEAD_LEN => return Heard::Head(end),
                None if self.read.len() <= MAX_HEAD_LEN => {}
                _ => return Heard::Gone,
            }
        }
    }

    /// The page, or that there is nothing here. A new connection takes this
    /// much without waiting, and a browser that doesn't loses only the page.
    fn reply(mut self, taken: bool) {
        let (status, headers, body) = if taken {
            ("200 OK", PAGE_HEADERS, PAGE)
        } else {
            ("404 Not Found", "", "")
        };
        let reply = format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = self.stream.write_all(reply.as_bytes());
        let _ = self.stream.shutdown(Shutdown::Write);
    }
}

#[cfg(test)]
#[path = "listener_tests.rs"]
mod tests;
