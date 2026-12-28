//! JSON lines with open files beside them, over a Unix socket.

use std::io::{self, ErrorKind, IoSlice, IoSliceMut, Write};
use std::mem::MaybeUninit;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use serde::Serialize;

/// Longest line, without its end.
pub const MAX_LINE_LEN: usize = 1024 * 1024;
/// Most open files beside one line.
pub const MAX_DESCRIPTORS: usize = 3;
/// Bytes read at once.
const CHUNK_LEN: usize = 16 * 1024;

/// One line, and the open files sent with it.
#[derive(Debug)]
pub struct Line {
    /// The JSON text.
    pub text: Vec<u8>,
    /// In the order they were sent. They close when dropped, and no program
    /// started meanwhile inherits them.
    pub descriptors: Vec<OwnedFd>,
}

/// How long [`Lines::next`] waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Until a line comes or the other side closes.
    Forever,
    /// The whole line must be here by then, or it fails with
    /// [`ErrorKind::TimedOut`].
    Until(Instant),
    /// Only what already came: otherwise it fails with
    /// [`ErrorKind::WouldBlock`], and a later call goes on from there.
    Now,
}

/// Reads the lines of one connection.
#[derive(Debug)]
pub struct Lines {
    stream: UnixStream,
    text: Vec<u8>,
    descriptors: Vec<OwnedFd>,
}

impl Lines {
    /// Reads from `stream`.
    #[must_use]
    pub fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            text: Vec::new(),
            descriptors: Vec::new(),
        }
    }

    /// The connection.
    #[must_use]
    pub fn stream(&self) -> &UnixStream {
        &self.stream
    }

    /// The next line, or `None` when the other side closed between lines.
    ///
    /// # Errors
    /// See [`Wait`]. Any other error means that this connection can't be
    /// trusted to be in step any more: a line that is too long or cut, or
    /// open files that are too many or don't belong to one line.
    pub fn next(&mut self, wait: Wait) -> io::Result<Option<Line>> {
        let mut searched = 0;
        loop {
            let end = self.text[searched..].iter().position(|&b| b == b'\n');
            if let Some(end) = end.map(|at| searched + at) {
                let rest = self.text.split_off(end + 1);
                if !rest.is_empty() && !self.descriptors.is_empty() {
                    return Err(broken("open files between two lines"));
                }
                let mut text = std::mem::replace(&mut self.text, rest);
                text.pop();
                return Ok(Some(Line {
                    text,
                    descriptors: std::mem::take(&mut self.descriptors),
                }));
            }
            searched = self.text.len();
            if searched > MAX_LINE_LEN {
                return Err(broken("the line is too long"));
            }
            if self.receive(wait)? == 0 {
                return if self.text.is_empty() && self.descriptors.is_empty() {
                    Ok(None)
                } else {
                    Err(broken("the line is cut"))
                };
            }
        }
    }

    /// Reads once, and returns how many bytes came.
    fn receive(&mut self, wait: Wait) -> io::Result<usize> {
        let mut flags = RecvFlags::CMSG_CLOEXEC;
        match wait {
            Wait::Forever => self.stream.set_read_timeout(None)?,
            Wait::Until(end) => self.stream.set_read_timeout(Some(time_left(end)?))?,
            Wait::Now => flags |= RecvFlags::DONTWAIT,
        }
        let mut chunk = [0; CHUNK_LEN];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_DESCRIPTORS))];
        let mut beside = RecvAncillaryBuffer::new(&mut space);
        let received = loop {
            let mut into = [IoSliceMut::new(&mut chunk)];
            match recvmsg(&self.stream, &mut into, &mut beside, flags) {
                Err(rustix::io::Errno::INTR) => {}
                Err(rustix::io::Errno::AGAIN) if wait != Wait::Now => {
                    return Err(ErrorKind::TimedOut.into());
                }
                other => break other?,
            }
        };
        for message in beside.drain() {
            if let RecvAncillaryMessage::ScmRights(files) = message {
                self.descriptors.extend(files);
            }
        }
        let cut = received.flags.contains(ReturnFlags::CTRUNC);
        if cut || self.descriptors.len() > MAX_DESCRIPTORS {
            self.descriptors.clear();
            return Err(broken("too many open files"));
        }
        self.text.extend_from_slice(&chunk[..received.bytes]);
        Ok(received.bytes)
    }
}

/// Sends `message` as one line, with `descriptors` beside it.
///
/// # Errors
/// When it can't be sent whole. The connection is then of no more use.
pub fn send_line(
    mut stream: &UnixStream,
    message: &impl Serialize,
    descriptors: &[BorrowedFd<'_>],
) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    if line.len() > MAX_LINE_LEN || descriptors.len() > MAX_DESCRIPTORS {
        return Err(ErrorKind::InvalidInput.into());
    }
    line.push(b'\n');
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_DESCRIPTORS))];
    let mut beside = SendAncillaryBuffer::new(&mut space);
    if !descriptors.is_empty() {
        beside.push(SendAncillaryMessage::ScmRights(descriptors));
    }
    let sent = loop {
        let from = [IoSlice::new(&line)];
        match sendmsg(stream, &from, &mut beside, SendFlags::NOSIGNAL) {
            Err(rustix::io::Errno::INTR) => {}
            other => break other?,
        }
    };
    stream.write_all(&line[sent..])
}

fn time_left(end: Instant) -> io::Result<Duration> {
    let left = end.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(ErrorKind::TimedOut.into());
    }
    Ok(left)
}

fn broken(why: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, why)
}

#[cfg(test)]
#[path = "lines_tests.rs"]
mod tests;
