//! A JSON-RPC connection over a [`crate::codec`] framed byte stream.
//!
//! [`Connection::start`] spawns two tokio tasks: a reader that routes
//! responses to the request that is waiting for them and forwards everything
//! else (server-to-client requests and notifications) to an [`Incoming`]
//! [`mailbox`], and a writer that serializes outgoing messages so frames never
//! interleave. Dropping an unfinished [`Connection::request`] future sends
//! `$/cancelRequest` for it, so abandoned work (a hover the cursor already
//! left) does not keep the server busy.
//!
//! The connection closes when either direction fails: the server's output
//! ends, or a write to its input fails. Closing fails every waiting request
//! with [`RequestError::Closed`], and no request can start waiting after it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::mailbox::{self, IncomingReceiver};
use crate::codec::{DEFAULT_MAX_FRAME_LEN, FrameReader, FrameWriter};
use crate::jsonrpc::{
    Message, Notification, Request, RequestId, ResponseError, encode_notification, encode_request,
    encode_response, error_codes,
};

/// A message the server sent that is not a response to one of ours.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    /// The server asks the client something (`workspace/configuration`,
    /// `window/workDoneProgress/create`, ...). Answer with
    /// [`Connection::respond`].
    Request(Request),
    /// One-way message (`textDocument/publishDiagnostics`, `$/progress`, ...).
    Notification(Notification),
}

/// Why a request produced no result.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum RequestError {
    /// The connection is closed (server exited or the stream broke).
    #[error("language server connection closed")]
    Closed,
    /// The request was cancelled (`RequestCancelled` / `ServerCancelled`).
    #[error("request cancelled")]
    Cancelled,
    /// The document changed while the request ran; the result was dropped.
    #[error("result is stale: the document changed")]
    Stale,
    /// The server answered with an error.
    #[error(transparent)]
    Server(#[from] ResponseError),
    /// The result did not match the expected type.
    #[error("unexpected result shape: {0}")]
    Decode(String),
}

type Waiter = oneshot::Sender<Result<Value, ResponseError>>;

/// Requests waiting for a response, and whether the connection is closed.
///
/// One lock covers both, so a request either starts waiting before the
/// connection closes (and is then failed by the close) or sees it closed.
#[derive(Debug, Default)]
struct Waiters {
    closed: bool,
    by_id: HashMap<RequestId, Waiter>,
}

impl Waiters {
    /// Marks the connection closed and fails every waiter: dropping a
    /// sender wakes its request with [`RequestError::Closed`].
    fn close(&mut self) {
        self.closed = true;
        self.by_id.clear();
    }
}

type Shared = Arc<Mutex<Waiters>>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Settings of a [`Connection`] that differ between peers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectionOptions {
    /// Largest frame body accepted from the peer; a bigger one closes the
    /// connection (the stream cannot be resynchronised).
    pub max_frame_len: usize,
    /// Name used in log lines (`"lsp"`, `"plugin"`).
    pub label: &'static str,
}

impl Default for ConnectionOptions {
    fn default() -> Self {
        Self {
            max_frame_len: DEFAULT_MAX_FRAME_LEN,
            label: "lsp",
        }
    }
}

/// The client side of a JSON-RPC connection. Cheap to share behind an `Arc`.
#[derive(Debug)]
pub struct Connection {
    outgoing: mpsc::UnboundedSender<Arc<[u8]>>,
    waiters: Shared,
    next_id: AtomicI64,
    reader_task: JoinHandle<()>,
}

impl Connection {
    /// Starts the reader and writer tasks. Must run inside a tokio runtime.
    ///
    /// Returns the connection and the mailbox of [`Incoming`] messages; the
    /// mailbox ends when the server's output ends.
    pub fn start<R, W>(reader: R, writer: W) -> (Self, IncomingReceiver)
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        Self::start_with(reader, writer, ConnectionOptions::default())
    }

    /// Like [`Connection::start`], with explicit [`ConnectionOptions`].
    pub fn start_with<R, W>(
        reader: R,
        writer: W,
        options: ConnectionOptions,
    ) -> (Self, IncomingReceiver)
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let ConnectionOptions {
            max_frame_len,
            label,
        } = options;
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Arc<[u8]>>();
        let (in_tx, in_rx) = mailbox::mailbox();
        let waiters: Shared = Arc::default();

        let reader_waiters = Arc::clone(&waiters);
        let reader_out = out_tx.clone();
        let reader_task = tokio::spawn(async move {
            let mut reader = FrameReader::with_max_frame_len(reader, max_frame_len);
            loop {
                let body = match reader.read_frame().await {
                    Ok(Some(body)) => body,
                    Ok(None) => break,
                    Err(err) => {
                        tracing::warn!("{label}: read failed: {err}");
                        break;
                    }
                };
                match Message::from_slice(&body) {
                    Ok(Message::Response(resp)) => {
                        let waiter = resp
                            .id
                            .as_ref()
                            .and_then(|id| lock(&reader_waiters).by_id.remove(id));
                        match waiter {
                            Some(tx) => {
                                let _ = tx.send(resp.result);
                            }
                            None => {
                                tracing::debug!("{label}: response for unknown id {:?}", resp.id);
                            }
                        }
                    }
                    Ok(Message::Request(req)) => deliver(&in_tx, Incoming::Request(req)),
                    Ok(Message::Notification(note)) => {
                        deliver(&in_tx, Incoming::Notification(note));
                    }
                    Err(err) => {
                        tracing::warn!("{label}: bad message from peer: {err}");
                        let error = ResponseError::new(err.code(), err.to_string());
                        let frame = Arc::from(encode_response::<Value>(None, Err(&error)));
                        let _ = reader_out.send(frame);
                    }
                }
            }
            lock(&reader_waiters).close();
        });

        let writer_waiters = Arc::clone(&waiters);
        let reader_abort = reader_task.abort_handle();
        tokio::spawn(async move {
            let mut writer = FrameWriter::new(writer);
            while let Some(frame) = out_rx.recv().await {
                if let Err(err) = writer.write_frame(&frame).await {
                    tracing::warn!("{label}: write failed: {err}");
                    // The server can no longer hear us, so nothing it says
                    // can complete: close both directions now. Returning
                    // drops `out_rx`, so later sends fail with `Closed`.
                    lock(&writer_waiters).close();
                    reader_abort.abort();
                    return;
                }
            }
        });

        let conn = Self {
            outgoing: out_tx,
            waiters,
            next_id: AtomicI64::new(1),
            reader_task,
        };
        (conn, in_rx)
    }

    /// Sends a request and waits for its result.
    ///
    /// Dropping the returned future before it completes sends
    /// `$/cancelRequest` to the server.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone,
    /// [`RequestError::Cancelled`] / [`RequestError::Stale`] for the LSP
    /// cancellation codes, [`RequestError::Server`] for other server errors.
    pub async fn request(
        &self,
        method: &str,
        params: Option<Value>,
    ) -> Result<Value, RequestError> {
        self.request_typed(method, params.as_ref()).await
    }

    /// Sends a request with typed parameters encoded directly to JSON and waits for its result.
    ///
    /// Dropping the returned future before it completes sends `$/cancelRequest`.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone,
    /// [`RequestError::Cancelled`] / [`RequestError::Stale`] for the LSP
    /// cancellation codes, [`RequestError::Server`] for other server errors.
    pub async fn request_typed<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: Option<&P>,
    ) -> Result<Value, RequestError> {
        if self.is_closed() {
            return Err(RequestError::Closed);
        }
        let id = RequestId::Number(self.next_id.fetch_add(1, Ordering::Relaxed));
        let frame = Arc::from(encode_request(&id, method, params));
        self.request_raw(id, frame).await
    }

    async fn request_raw(&self, id: RequestId, frame: Arc<[u8]>) -> Result<Value, RequestError> {
        let (tx, rx) = oneshot::channel();
        {
            let mut waiters = lock(&self.waiters);
            if waiters.closed {
                return Err(RequestError::Closed);
            }
            waiters.by_id.insert(id.clone(), tx);
        }
        // From here on, dropping the guard removes the waiter again.
        let mut guard = CancelGuard {
            conn: self,
            id: Some(id),
        };
        self.send_frame(frame)?;
        let result = rx.await;
        guard.disarm();
        match result {
            Err(_) => Err(RequestError::Closed),
            Ok(Ok(value)) => Ok(value),
            Ok(Err(err)) => Err(match err.code {
                error_codes::REQUEST_CANCELLED | error_codes::SERVER_CANCELLED => {
                    RequestError::Cancelled
                }
                error_codes::CONTENT_MODIFIED => RequestError::Stale,
                _ => RequestError::Server(err),
            }),
        }
    }

    /// Sends a notification.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "keep public Connection signature backward-compatible"
    )]
    pub fn notify(&self, method: &str, params: Option<Value>) -> Result<(), RequestError> {
        self.notify_typed(method, params.as_ref())
    }

    /// Sends a notification with typed parameters encoded directly to JSON.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn notify_typed<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: Option<&P>,
    ) -> Result<(), RequestError> {
        if self.is_closed() {
            return Err(RequestError::Closed);
        }
        self.send_frame(Arc::from(encode_notification(method, params)))
    }

    /// Sends a pre-encoded notification frame.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn notify_raw(&self, frame: Arc<[u8]>) -> Result<(), RequestError> {
        self.send_frame(frame)
    }

    /// Answers a server-to-client request.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "keep public Connection signature backward-compatible"
    )]
    pub fn respond(
        &self,
        id: RequestId,
        result: Result<Value, ResponseError>,
    ) -> Result<(), RequestError> {
        if self.is_closed() {
            return Err(RequestError::Closed);
        }
        self.send_frame(Arc::from(encode_response(Some(&id), result.as_ref())))
    }

    /// Queues `frame` for the writer, unless the connection is closed.
    fn send_frame(&self, frame: Arc<[u8]>) -> Result<(), RequestError> {
        if self.is_closed() {
            return Err(RequestError::Closed);
        }
        self.outgoing.send(frame).map_err(|_| RequestError::Closed)
    }

    /// Number of requests still waiting for a response.
    #[must_use]
    pub fn pending_requests(&self) -> usize {
        lock(&self.waiters).by_id.len()
    }

    /// Whether the connection is closed: the server's output ended or a
    /// write to it failed.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        lock(&self.waiters).closed
    }
}

/// Queues a server message; nobody listening is not an error.
fn deliver(to: &mailbox::Sender<mailbox::IncomingKey, Incoming>, message: Incoming) {
    let _ = to.send(mailbox::delivery(&message), message);
}

impl Drop for Connection {
    fn drop(&mut self) {
        // The writer drains what is queued, then stops once the reader (which
        // holds the last other sender) is gone.
        self.reader_task.abort();
    }
}

/// Sends `$/cancelRequest` if a request future is dropped before its response.
struct CancelGuard<'a> {
    conn: &'a Connection,
    id: Option<RequestId>,
}

impl CancelGuard<'_> {
    fn disarm(&mut self) {
        self.id = None;
    }
}

#[derive(Serialize)]
struct CancelParams<'a> {
    id: &'a RequestId,
}

impl Drop for CancelGuard<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take()
            && lock(&self.conn.waiters).by_id.remove(&id).is_some()
        {
            let _ = self
                .conn
                .notify_typed("$/cancelRequest", Some(&CancelParams { id: &id }));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use std::time::Duration;

    use tokio::io::AsyncWrite;

    use super::*;

    /// A server input whose every write fails, as when the server died.
    struct BrokenPipe;

    impl AsyncWrite for BrokenPipe {
        fn poll_write(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            _: &[u8],
        ) -> Poll<io::Result<usize>> {
            Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_failed_write_closes_the_connection_and_fails_requests() {
        // The server's output stays open, so only the write can fail.
        let (client_out, _server_in) = tokio::io::duplex(64);
        let (conn, _incoming) = Connection::start(client_out, BrokenPipe);

        let first = tokio::time::timeout(Duration::from_secs(5), conn.request("a", None))
            .await
            .expect("a request on a broken pipe must not hang");
        assert_eq!(first, Err(RequestError::Closed));
        assert!(conn.is_closed());
        assert_eq!(conn.pending_requests(), 0);

        // After the close, requests fail at once and nothing is left behind.
        assert_eq!(conn.request("b", None).await, Err(RequestError::Closed));
        assert_eq!(conn.pending_requests(), 0);
        assert_eq!(conn.notify("c", None), Err(RequestError::Closed));
    }
}
