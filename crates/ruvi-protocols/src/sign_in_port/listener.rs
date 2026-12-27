//! The listener of [`SignInPorts`].

use std::io::{self, ErrorKind, PipeReader, PipeWriter, Read as _, Write as _};
use std::net::{Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use ruvi_plugin_sdk::services::{Lines, SignInAnswer, SignInListen, send_line};

use super::request::{answer, check};
use crate::http_head::{MAX_HEAD_LEN, find_end};

/// Browser connections at once. One more closes the oldest.
const MAX_GUESTS: usize = 16;
const READ_LEN: usize = 4 * 1024;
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
    /// The service, to read a line.
    service: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            open: Duration::from_secs(10 * 60),
            request: Duration::from_secs(10),
            service: Duration::from_secs(10),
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
    refused: Option<&'static str>,
    limits: Limits,
}

impl SignInPorts {
    /// For one service. With a reason to refuse, it opens no port and says so.
    ///
    /// # Errors
    /// When the system has no more open files to give.
    pub fn new(refused: Option<&'static str>) -> io::Result<Self> {
        Self::with_limits(refused, Limits::default())
    }

    fn with_limits(refused: Option<&'static str>, limits: Limits) -> io::Result<Self> {
        let (closing, open) = io::pipe()?;
        Ok(Self {
            state: Mutex::new(State {
                taken: false,
                open: Some(open),
            }),
            freed: Condvar::new(),
            closing,
            refused,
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
        service.set_write_timeout(Some(self.limits.service))?;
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
            if left.is_zero() {
                return Ok(());
            }
            let ready = wait(
                [service.as_fd(), self.closing.as_fd()],
                &listeners,
                &guests,
                left,
            )?;
            // The service has nothing more to say, so any word ends it too.
            if ready.is_over {
                return Ok(());
            }
            guests = hear(guests, &ready.guests, asked, &say)?;
            for listener in &listeners {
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
        if let Some(reason) = self.refused {
            return Err(reason.to_owned());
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

/// Listens on `port` of this computer alone. `localhost` may be either
/// address, so a program that has one of them keeps the port.
fn listen(port: u16) -> io::Result<Vec<TcpListener>> {
    let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let mut listeners = vec![v4];
    match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
        Ok(v6) => listeners.push(v6),
        Err(error) if error.kind() == ErrorKind::AddrInUse => return Err(error),
        // This computer has no IPv6.
        Err(_) => {}
    }
    for listener in &listeners {
        listener.set_nonblocking(true)?;
    }
    Ok(listeners)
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

/// Takes the browsers that wait.
fn welcome(listener: &TcpListener, guests: &mut Vec<Guest>, limit: Duration) -> io::Result<()> {
    loop {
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
                    let target = answer(&guest.read[..end], asked);
                    let found = target.is_some();
                    if let Some(target) = target {
                        say(&SignInAnswer::Answer { target })?;
                    }
                    guest.reply(found);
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
            match self.stream.read(&mut chunk) {
                Ok(0) => return Heard::Gone,
                Ok(count) => self.read.extend_from_slice(&chunk[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Heard::Part,
                Err(_) => return Heard::Gone,
            }
            match find_end(&self.read) {
                Some(end) if end <= MAX_HEAD_LEN => return Heard::Head(end),
                None if self.read.len() <= MAX_HEAD_LEN => {}
                _ => return Heard::Gone,
            }
        }
    }

    /// The page, or that there is nothing here. A new connection takes this
    /// much without waiting, and a browser that doesn't loses only the page.
    fn reply(mut self, found: bool) {
        let (status, headers, body) = if found {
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
