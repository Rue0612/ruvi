//! Async calls from a plugin to Ruvi over `tokio::sync` channels. Messages go
//! out through one writer task; answers come back through [`Host::complete`],
//! called by the stdin reader.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ::tokio::sync::{mpsc, oneshot};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub use crate::host::{CANCEL_REQUEST, HostError, INTERNAL_ERROR, JSONRPC};
use crate::host::{notification_message, parse_completion, request_message, response_message};

type Waiter = oneshot::Sender<Result<Value, HostError>>;

struct Inner {
    out: mpsc::UnboundedSender<Value>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, Waiter>>,
}

/// A cheap, cloneable async handle for talking to Ruvi.
#[derive(Clone)]
pub struct Host {
    inner: Arc<Inner>,
}

impl Host {
    /// A host whose outgoing messages go to `out` (written to stdout by the
    /// writer task).
    #[must_use]
    pub fn new(out: mpsc::UnboundedSender<Value>) -> Self {
        Self {
            inner: Arc::new(Inner {
                out,
                next_id: AtomicU64::new(1),
                pending: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Sends a request and returns its JSON-RPC id along with the oneshot
    /// receiver for Ruvi's answer. Call [`Self::cancel`] with the id to abort
    /// the request and ignore any late answer.
    pub fn start_request<P: Serialize>(
        &self,
        method: &str,
        params: &P,
    ) -> Result<(u64, oneshot::Receiver<Result<Value, HostError>>), HostError> {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.lock_pending().insert(id, tx);
        let message = request_message(id, method, params);
        if self.inner.out.send(message).is_err() {
            self.lock_pending().remove(&id);
            return Err(HostError::internal("Ruvi is gone"));
        }
        Ok((id, rx))
    }

    /// Cancels an in-flight request started via [`Self::start_request`]:
    /// forgets its waiter so any late answer is ignored, and sends
    /// `$/cancelRequest`. Ruvi does not act on it yet, so a question or other
    /// UI the request opened stays on screen.
    pub fn cancel(&self, id: u64) {
        self.lock_pending().remove(&id);
        self.notify(CANCEL_REQUEST, &json!({ "id": id }));
    }

    /// Sends a request and waits for Ruvi's answer. Requests that wait for
    /// the user (a question, a review) have no timeout: Ruvi answers when the
    /// user does, or the plugin stops.
    pub async fn request<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: &P,
    ) -> Result<R, HostError> {
        let (_id, rx) = self.start_request(method, params)?;
        let value = rx
            .await
            .map_err(|_| HostError::internal("Ruvi is gone"))??;
        serde_json::from_value(value)
            .map_err(|err| HostError::internal(format!("bad answer to {method}: {err}")))
    }

    /// Sends a notification; nothing comes back.
    pub fn notify<P: Serialize>(&self, method: &str, params: &P) {
        let message = notification_message(method, params);
        // A closed channel means the plugin is stopping; nothing to report to.
        let _ = self.inner.out.send(message);
    }

    /// Answers a request from Ruvi.
    pub fn respond(&self, id: &Value, result: Result<Value, HostError>) {
        let message = response_message(id, result);
        let _ = self.inner.out.send(message);
    }

    /// Wakes any pending request waiters and asks the writer to stop after the
    /// messages already queued.
    pub fn close(&self) {
        self.lock_pending().clear();
        let _ = self.inner.out.send(Value::Null);
    }

    /// Hands Ruvi's answer to the request that waits for it. Unknown ids are
    /// ignored (the waiter gave up).
    pub fn complete(&self, message: &Value) {
        let Some((id, result)) = parse_completion(message) else {
            return;
        };
        let Some(waiter) = self.lock_pending().remove(&id) else {
            return;
        };
        let _ = waiter.send(result);
    }

    fn lock_pending(&self) -> MutexGuard<'_, HashMap<u64, Waiter>> {
        // A panic while holding the lock leaves the map usable.
        self.inner
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
