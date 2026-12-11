//! A JSON-RPC connection over a [`crate::codec`] framed byte stream.
//!
//! [`Connection::start`] spawns two tokio tasks: a reader that routes
//! responses to the request that is waiting for them and forwards everything
//! else (server-to-client requests and notifications) to an [`Incoming`]
//! channel, and a writer that serializes outgoing messages so frames never
//! interleave. Dropping an unfinished [`Connection::request`] future sends
//! `$/cancelRequest` for it, so abandoned work (a hover the cursor already
//! left) does not keep the server busy.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::codec::{FrameReader, FrameWriter};
use crate::jsonrpc::{Message, Notification, Request, RequestId, ResponseError, error_codes};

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

type Pending = Arc<Mutex<HashMap<RequestId, oneshot::Sender<Result<Value, ResponseError>>>>>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The client side of a JSON-RPC connection. Cheap to share behind an `Arc`.
#[derive(Debug)]
pub struct Connection {
    outgoing: mpsc::UnboundedSender<Message>,
    pending: Pending,
    next_id: AtomicI64,
    reader_task: JoinHandle<()>,
}

impl Connection {
    /// Starts the reader and writer tasks. Must run inside a tokio runtime.
    ///
    /// Returns the connection and the channel of [`Incoming`] messages; the
    /// channel closes when the server's output ends.
    pub fn start<R, W>(reader: R, writer: W) -> (Self, mpsc::UnboundedReceiver<Incoming>)
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
        let (in_tx, in_rx) = mpsc::unbounded_channel();
        let pending: Pending = Arc::default();

        tokio::spawn(async move {
            let mut writer = FrameWriter::new(writer);
            while let Some(message) = out_rx.recv().await {
                if let Err(err) = writer.write_frame(&message.to_vec()).await {
                    tracing::warn!("lsp: write failed: {err}");
                    break;
                }
            }
        });

        let reader_pending = Arc::clone(&pending);
        let reader_out = out_tx.clone();
        let reader_task = tokio::spawn(async move {
            let mut reader = FrameReader::new(reader);
            loop {
                let body = match reader.read_frame().await {
                    Ok(Some(body)) => body,
                    Ok(None) => break,
                    Err(err) => {
                        tracing::warn!("lsp: read failed: {err}");
                        break;
                    }
                };
                match Message::from_slice(&body) {
                    Ok(Message::Response(resp)) => {
                        let waiter = resp
                            .id
                            .as_ref()
                            .and_then(|id| lock(&reader_pending).remove(id));
                        match waiter {
                            Some(tx) => {
                                let _ = tx.send(resp.result);
                            }
                            None => tracing::debug!("lsp: response for unknown id {:?}", resp.id),
                        }
                    }
                    Ok(Message::Request(req)) => {
                        let _ = in_tx.send(Incoming::Request(req));
                    }
                    Ok(Message::Notification(note)) => {
                        let _ = in_tx.send(Incoming::Notification(note));
                    }
                    Err(err) => {
                        tracing::warn!("lsp: bad message from server: {err}");
                        let _ = reader_out.send(Message::response_err(
                            None,
                            ResponseError::new(err.code(), err.to_string()),
                        ));
                    }
                }
            }
            // Fail every waiter: dropping the senders wakes them with Closed.
            lock(&reader_pending).clear();
        });

        let conn = Self {
            outgoing: out_tx,
            pending,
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
        let id = RequestId::Number(self.next_id.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id.clone(), tx);
        let mut guard = CancelGuard {
            conn: self,
            id: Some(id.clone()),
        };
        if self
            .outgoing
            .send(Message::request(id, method, params))
            .is_err()
        {
            guard.disarm();
            return Err(RequestError::Closed);
        }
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
    pub fn notify(&self, method: &str, params: Option<Value>) -> Result<(), RequestError> {
        self.outgoing
            .send(Message::notification(method, params))
            .map_err(|_| RequestError::Closed)
    }

    /// Answers a server-to-client request.
    ///
    /// # Errors
    ///
    /// [`RequestError::Closed`] if the connection is gone.
    pub fn respond(
        &self,
        id: RequestId,
        result: Result<Value, ResponseError>,
    ) -> Result<(), RequestError> {
        let message = match result {
            Ok(value) => Message::response_ok(id, value),
            Err(err) => Message::response_err(Some(id), err),
        };
        self.outgoing
            .send(message)
            .map_err(|_| RequestError::Closed)
    }

    /// Number of requests still waiting for a response.
    #[must_use]
    pub fn pending_requests(&self) -> usize {
        lock(&self.pending).len()
    }

    /// Whether the server's output has ended.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.reader_task.is_finished()
    }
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

impl Drop for CancelGuard<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            if lock(&self.conn.pending).remove(&id).is_some() {
                let id_value = match &id {
                    RequestId::Number(n) => json!(n),
                    RequestId::String(s) => json!(s),
                };
                let _ = self
                    .conn
                    .notify("$/cancelRequest", Some(json!({ "id": id_value })));
            }
        }
    }
}
