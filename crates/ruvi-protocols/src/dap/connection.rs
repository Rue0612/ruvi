//! A connection to a debug adapter over a [`crate::codec`] framed stream.
//!
//! [`Connection::start`] spawns two tokio tasks: a reader that hands each
//! response to the request waiting for it and queues events, and a writer.
//!
//! [`Connection::request`] sends at once and returns a [`PendingResponse`] to
//! wait on. That keeps requests in the order they were made, and lets a start
//! go on while `launch` is still unanswered: adapters answer it only after
//! `configurationDone`.
//!
//! An adapter can ask its client to run a program (`runInTerminal`) or to
//! open another session (`startDebugging`). Ruvi refuses both, always.
//!
//! The connection closes when either direction fails. Closing fails every
//! waiting request with [`RequestError::Closed`], and the events end.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::message::{self, Event, Message, Response, ReverseRequest};
use crate::codec::{FrameReader, FrameWriter};
use crate::lsp::mailbox::{self, Delivery};

/// Why a request produced no result.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum RequestError {
    /// The adapter exited or the stream broke.
    #[error("the debugger is not running")]
    Closed,
    /// The adapter gave up on the request, for example because the program
    /// went on before its variables were read.
    #[error("request cancelled")]
    Cancelled,
    /// The adapter refused; its text for the user.
    #[error("{0}")]
    Refused(String),
    /// The arguments have no JSON form.
    #[error("could not encode the request: {0}")]
    Encode(String),
    /// The answer did not have the expected shape.
    #[error("unexpected answer from the debugger: {0}")]
    Decode(String),
}

/// The events of one connection, in order. Ends when the connection closes.
pub type EventReceiver = mailbox::Receiver<EventKey, Event>;

/// What makes a newer event replace an older one that still waits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EventKey {
    /// `continued`. A logpoint in a loop sends one per pass.
    Continued,
    /// `breakpoint` for this id: each one carries the whole breakpoint.
    Breakpoint(i64),
}

/// What the queue may do with an event while it waits.
///
/// Losing one of the listed events would leave the editor with a wrong idea
/// of the session. The rest only informs, and a program that prints in a loop
/// must not fill the memory.
fn delivery(event: &Event) -> Delivery<EventKey> {
    match event.name.as_str() {
        "continued" => Delivery::Latest(EventKey::Continued),
        "breakpoint" => event
            .body
            .pointer("/breakpoint/id")
            .and_then(Value::as_i64)
            .map_or(Delivery::Always, |id| {
                Delivery::Latest(EventKey::Breakpoint(id))
            }),
        "initialized" | "stopped" | "exited" | "terminated" | "process" | "capabilities"
        | "invalidated" => Delivery::Always,
        _ => Delivery::Droppable,
    }
}

type Waiter = oneshot::Sender<Result<Value, RequestError>>;

#[derive(Debug)]
struct State {
    /// The `seq` of the last message sent.
    last_seq: i64,
    waiters: HashMap<i64, Waiter>,
    /// Frames for the writer; `None` once the connection is closed.
    outgoing: Option<mpsc::UnboundedSender<Vec<u8>>>,
}

/// One lock covers the number, the waiter and the queue, so messages go out
/// in the order of their `seq` and nothing starts waiting after the close.
#[derive(Debug)]
struct Shared(Mutex<State>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Fails every waiter: dropping its sender wakes it with
    /// [`RequestError::Closed`]. The writer sends what is queued and stops.
    fn close(&self) {
        let mut state = self.lock();
        state.outgoing = None;
        state.waiters.clear();
    }

    fn answer(&self, response: Response) {
        let Some(waiter) = self.lock().waiters.remove(&response.request_seq) else {
            log::debug!("dap: nobody waits for response {}", response.request_seq);
            return;
        };
        let _ = waiter.send(result_of(response));
    }

    fn refuse(&self, request: &ReverseRequest) {
        log::warn!("dap: refused `{}` from the adapter", request.command);
        let mut state = self.lock();
        let seq = state.last_seq + 1;
        if let Ok(frame) = message::encode_refusal(seq, request, "Ruvi does not allow this")
            && let Some(outgoing) = &state.outgoing
            && outgoing.send(frame).is_ok()
        {
            state.last_seq = seq;
        }
    }
}

/// The spec's word for a cancelled request, and `codelldb`'s.
const CANCELLED: [&str; 2] = ["cancelled", "canceled"];

fn result_of(response: Response) -> Result<Value, RequestError> {
    if response.success {
        return Ok(response.body);
    }
    Err(match response.message.as_deref() {
        Some(reason) if CANCELLED.contains(&reason) => RequestError::Cancelled,
        _ => RequestError::Refused(response.error_text()),
    })
}

/// The client side of a debug session's stream. Dropping it closes it.
#[derive(Debug)]
pub struct Connection {
    shared: Arc<Shared>,
    reader_task: JoinHandle<()>,
}

impl Connection {
    /// Starts the reader and writer tasks. Must run inside a tokio runtime.
    pub fn start<R, W>(reader: R, writer: W) -> (Self, EventReceiver)
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (outgoing, frames) = mpsc::unbounded_channel();
        let (events, event_receiver) = mailbox::mailbox();
        let shared = Arc::new(Shared(Mutex::new(State {
            last_seq: 0,
            waiters: HashMap::new(),
            outgoing: Some(outgoing),
        })));
        let reader_task = tokio::spawn(read(reader, Arc::clone(&shared), events));
        tokio::spawn(write(
            writer,
            frames,
            Arc::clone(&shared),
            reader_task.abort_handle(),
        ));
        let connection = Self {
            shared,
            reader_task,
        };
        (connection, event_receiver)
    }

    /// Sends a request now. Dropping the [`PendingResponse`] ignores the
    /// answer; it does not take the request back.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] or [`RequestError::Encode`]; nothing was sent.
    pub fn request<P: Serialize + ?Sized>(
        &self,
        command: &str,
        arguments: Option<&P>,
    ) -> Result<PendingResponse, RequestError> {
        let (waiter, answer) = oneshot::channel();
        let mut state = self.shared.lock();
        let seq = state.last_seq + 1;
        let frame = message::encode_request(seq, command, arguments)
            .map_err(|err| RequestError::Encode(err.to_string()))?;
        let outgoing = state.outgoing.as_ref().ok_or(RequestError::Closed)?;
        outgoing.send(frame).map_err(|_| RequestError::Closed)?;
        state.last_seq = seq;
        state.waiters.insert(seq, waiter);
        drop(state);
        Ok(PendingResponse {
            shared: Arc::clone(&self.shared),
            seq,
            answer,
        })
    }

    /// Ends the adapter's input once everything queued is written, and fails
    /// what still waits.
    pub(super) fn close(&self) {
        self.shared.close();
    }

    /// Whether the adapter's output ended or a write to it failed.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.shared.lock().outgoing.is_none()
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.reader_task.abort();
        self.shared.close();
    }
}

/// A sent request that may not be answered yet.
#[derive(Debug)]
pub struct PendingResponse {
    shared: Arc<Shared>,
    seq: i64,
    answer: oneshot::Receiver<Result<Value, RequestError>>,
}

impl PendingResponse {
    /// Waits for the response's `body` (`null` when it has none).
    ///
    /// # Errors
    ///
    /// See [`RequestError`].
    pub async fn wait(mut self) -> Result<Value, RequestError> {
        (&mut self.answer)
            .await
            .unwrap_or(Err(RequestError::Closed))
    }
}

impl Drop for PendingResponse {
    fn drop(&mut self) {
        self.shared.lock().waiters.remove(&self.seq);
    }
}

async fn read<R: AsyncRead + Unpin>(
    reader: R,
    shared: Arc<Shared>,
    events: mailbox::Sender<EventKey, Event>,
) {
    let mut reader = FrameReader::new(reader);
    loop {
        let body = match reader.read_frame().await {
            Ok(Some(body)) => body,
            Ok(None) => break,
            Err(err) => {
                log::warn!("dap: read failed: {err}");
                break;
            }
        };
        match serde_json::from_slice(&body) {
            Ok(Message::Response(response)) => shared.answer(response),
            Ok(Message::Event(event)) => {
                // Nobody listening is not an error.
                let _ = events.send(delivery(&event), event);
            }
            Ok(Message::Request(request)) => shared.refuse(&request),
            Err(err) => log::warn!("dap: bad message from the adapter: {err}"),
        }
    }
    shared.close();
}

async fn write<W: AsyncWrite + Unpin>(
    writer: W,
    mut frames: mpsc::UnboundedReceiver<Vec<u8>>,
    shared: Arc<Shared>,
    reader: tokio::task::AbortHandle,
) {
    let mut writer = FrameWriter::new(writer);
    while let Some(frame) = frames.recv().await {
        if let Err(err) = writer.write_frame(&frame).await {
            log::warn!("dap: write failed: {err}");
            // The adapter can't hear us, so nothing it says can complete.
            shared.close();
            reader.abort();
            return;
        }
    }
}
