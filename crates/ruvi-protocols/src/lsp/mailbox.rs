//! A message queue where newer messages replace stale ones.
//!
//! A language server can publish faster than the editor reads: a big
//! workspace re-check sends thousands of `$/progress` reports and
//! `publishDiagnostics` for the same files. An unbounded channel keeps all
//! of them, although only the latest per file or progress token matters.
//!
//! A [`mailbox`] keeps memory bounded by what the editor needs:
//!
//! - [`Delivery::Latest`]: a message with the same key as one still queued
//!   replaces it. The new message goes to the back, so delivered messages
//!   keep the order in which they were sent.
//! - [`Delivery::Droppable`]: at most [`DROPPABLE_CAP`] are kept; past that
//!   the oldest is dropped (logs and other informational notifications).
//! - [`Delivery::Always`]: never dropped (server requests, which need an
//!   answer).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::Value;
use tokio::sync::Notify;

use super::connection::Incoming;

/// How many [`Delivery::Droppable`] messages may wait at once.
pub const DROPPABLE_CAP: usize = 1024;

/// What the queue may do with a message while it waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery<K> {
    /// Must be delivered.
    Always,
    /// Only the newest message with this key matters.
    Latest(K),
    /// May be dropped when too many are waiting.
    Droppable,
}

impl<K> Delivery<K> {
    /// The same policy with the key mapped by `f`.
    pub fn map<J>(self, f: impl FnOnce(K) -> J) -> Delivery<J> {
        match self {
            Self::Always => Delivery::Always,
            Self::Latest(key) => Delivery::Latest(f(key)),
            Self::Droppable => Delivery::Droppable,
        }
    }
}

/// What makes two server messages interchangeable.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IncomingKey {
    /// `textDocument/publishDiagnostics` for this document URI.
    Diagnostics(String),
    /// `$/progress` for this token (JSON text) and phase (`begin`,
    /// `report`, `end`). Only reports replace each other: the `begin`
    /// carries the title and the `end` closes the work, so neither may be
    /// replaced by a later report.
    Progress(String, String),
}

/// The delivery policy for a message from a language server.
#[must_use]
pub fn delivery(message: &Incoming) -> Delivery<IncomingKey> {
    let note = match message {
        Incoming::Request(_) => return Delivery::Always,
        Incoming::Notification(note) => note,
    };
    let param = |name: &str| note.params.as_ref().and_then(|p| p.get(name));
    let key = match note.method.as_str() {
        "textDocument/publishDiagnostics" => param("uri")
            .and_then(Value::as_str)
            .map(|uri| IncomingKey::Diagnostics(uri.to_owned())),
        "$/progress" => param("token").map(|token| {
            let phase = param("value")
                .and_then(|v| v.get("kind"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            // Tokens are integers or strings; the JSON text tells them apart.
            IncomingKey::Progress(token.to_string(), phase.to_owned())
        }),
        _ => None,
    };
    key.map_or(Delivery::Droppable, Delivery::Latest)
}

/// The [`Incoming`] messages of one connection.
pub type IncomingReceiver = Receiver<IncomingKey, Incoming>;

/// Creates a mailbox and returns its two ends.
#[must_use]
pub fn mailbox<K: Eq + Hash, T>() -> (Sender<K, T>, Receiver<K, T>) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            next_seq: 0,
            queue: BTreeMap::new(),
            latest: HashMap::new(),
            droppable: VecDeque::new(),
            senders: 1,
            receiver_alive: true,
        }),
        wake: Notify::new(),
    });
    (
        Sender {
            shared: Arc::clone(&shared),
        },
        Receiver { shared },
    )
}

struct Shared<K, T> {
    state: Mutex<State<K, T>>,
    /// Wakes the receiver after a push or when the last sender goes.
    wake: Notify,
}

impl<K, T> Shared<K, T> {
    fn lock(&self) -> MutexGuard<'_, State<K, T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct State<K, T> {
    next_seq: u64,
    /// Waiting messages by arrival order, with the key they were sent under.
    queue: BTreeMap<u64, (Option<K>, T)>,
    /// The waiting message of each key.
    latest: HashMap<K, u64>,
    /// The waiting droppable messages, oldest first.
    droppable: VecDeque<u64>,
    senders: usize,
    receiver_alive: bool,
}

impl<K: Eq + Hash + Clone, T> State<K, T> {
    fn push(&mut self, delivery: Delivery<K>, item: T) {
        let seq = self.next_seq;
        self.next_seq += 1;
        let key = match delivery {
            Delivery::Always => None,
            Delivery::Latest(key) => {
                if let Some(old) = self.latest.insert(key.clone(), seq) {
                    self.queue.remove(&old);
                }
                Some(key)
            }
            Delivery::Droppable => {
                self.droppable.push_back(seq);
                if self.droppable.len() > DROPPABLE_CAP
                    && let Some(oldest) = self.droppable.pop_front()
                {
                    self.queue.remove(&oldest);
                }
                None
            }
        };
        self.queue.insert(seq, (key, item));
    }

    fn pop(&mut self) -> Option<T> {
        let (seq, (key, item)) = self.queue.pop_first()?;
        match key {
            Some(key) => {
                self.latest.remove(&key);
            }
            None => {
                if self.droppable.front() == Some(&seq) {
                    self.droppable.pop_front();
                }
            }
        }
        Some(item)
    }
}

/// The sending end of a [`mailbox`]. Clone it to send from several tasks.
pub struct Sender<K, T> {
    shared: Arc<Shared<K, T>>,
}

/// The receiver is gone, so the message was not queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Disconnected;

impl<K: Eq + Hash + Clone, T> Sender<K, T> {
    /// Queues `item` under `delivery`.
    ///
    /// # Errors
    /// [`Disconnected`] if the receiver was dropped.
    pub fn send(&self, delivery: Delivery<K>, item: T) -> Result<(), Disconnected> {
        {
            let mut state = self.shared.lock();
            if !state.receiver_alive {
                return Err(Disconnected);
            }
            state.push(delivery, item);
        }
        self.shared.wake.notify_one();
        Ok(())
    }
}

impl<K, T> Clone for Sender<K, T> {
    fn clone(&self) -> Self {
        self.shared.lock().senders += 1;
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<K, T> Drop for Sender<K, T> {
    fn drop(&mut self) {
        let last = {
            let mut state = self.shared.lock();
            state.senders -= 1;
            state.senders == 0
        };
        if last {
            self.shared.wake.notify_one();
        }
    }
}

impl<K, T> std::fmt::Debug for Sender<K, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sender").finish_non_exhaustive()
    }
}

/// The receiving end of a [`mailbox`].
pub struct Receiver<K, T> {
    shared: Arc<Shared<K, T>>,
}

impl<K: Eq + Hash + Clone, T> Receiver<K, T> {
    /// The oldest waiting message, or `None` once every sender is gone and
    /// the queue is empty.
    pub async fn recv(&mut self) -> Option<T> {
        loop {
            {
                let mut state = self.shared.lock();
                if let Some(item) = state.pop() {
                    return Some(item);
                }
                if state.senders == 0 {
                    return None;
                }
            }
            // A push between the unlock and here leaves a permit, so this
            // returns at once instead of missing it.
            self.shared.wake.notified().await;
        }
    }

    /// The oldest waiting message, if any, without waiting.
    pub fn try_recv(&mut self) -> Option<T> {
        self.shared.lock().pop()
    }

    /// How many messages are waiting.
    #[must_use]
    pub fn len(&self) -> usize {
        self.shared.lock().queue.len()
    }

    /// Whether no message is waiting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<K, T> Drop for Receiver<K, T> {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.receiver_alive = false;
        state.queue.clear();
        state.latest.clear();
        state.droppable.clear();
    }
}

impl<K, T> std::fmt::Debug for Receiver<K, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Receiver").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::jsonrpc::{Notification, Request, RequestId};

    fn note(method: &str, params: Value) -> Incoming {
        Incoming::Notification(Notification {
            method: method.into(),
            params: Some(params),
        })
    }

    fn progress(token: &Value, n: u64) -> Incoming {
        note("$/progress", json!({"token": token, "value": {"n": n}}))
    }

    fn drain(rx: &mut Receiver<IncomingKey, Incoming>) -> Vec<Incoming> {
        std::iter::from_fn(|| rx.try_recv()).collect()
    }

    fn send(tx: &Sender<IncomingKey, Incoming>, message: Incoming) {
        tx.send(delivery(&message), message).unwrap();
    }

    #[test]
    fn server_messages_get_their_delivery_policy() {
        let request = Incoming::Request(Request {
            id: RequestId::Number(1),
            method: "workspace/applyEdit".into(),
            params: None,
        });
        assert_eq!(delivery(&request), Delivery::Always);
        assert_eq!(
            delivery(&note(
                "textDocument/publishDiagnostics",
                json!({"uri": "file:///a.rs", "diagnostics": []})
            )),
            Delivery::Latest(IncomingKey::Diagnostics("file:///a.rs".into()))
        );
        // Integer and string tokens with the same digits are different.
        assert_ne!(
            delivery(&progress(&json!(1), 0)),
            delivery(&progress(&json!("1"), 0))
        );
        assert_eq!(
            delivery(&note(
                "window/logMessage",
                json!({"type": 3, "message": "hi"})
            )),
            Delivery::Droppable
        );
        assert_eq!(
            delivery(&note("$/progress", json!({}))),
            Delivery::Droppable
        );
    }

    #[test]
    fn the_latest_message_per_key_wins_and_order_is_kept() {
        let (tx, mut rx) = mailbox();
        send(&tx, progress(&json!("a"), 1));
        send(&tx, note("window/logMessage", json!({"message": "x"})));
        send(&tx, progress(&json!("b"), 1));
        send(&tx, progress(&json!("a"), 2));
        assert_eq!(
            drain(&mut rx),
            vec![
                note("window/logMessage", json!({"message": "x"})),
                progress(&json!("b"), 1),
                progress(&json!("a"), 2),
            ]
        );
        // Once delivered, a key starts over.
        send(&tx, progress(&json!("a"), 3));
        assert_eq!(drain(&mut rx), vec![progress(&json!("a"), 3)]);
    }

    #[test]
    fn a_progress_flood_keeps_one_message_per_token() {
        let (tx, mut rx) = mailbox();
        for n in 0..10_000 {
            send(&tx, progress(&json!("index"), n));
        }
        assert_eq!(rx.len(), 1);
        {
            let state = rx.shared.lock();
            assert_eq!(state.latest.len(), 1);
            assert!(state.droppable.is_empty());
        }
        assert_eq!(drain(&mut rx), vec![progress(&json!("index"), 9_999)]);
    }

    #[test]
    fn a_progress_begin_and_end_survive_a_flood_of_reports() {
        // Regression: the editor needs the `begin` for the title. When it
        // shared a key with the reports, a burst replaced it and the
        // progress window never learned what the work was.
        let phase = |kind: &str, n: u64| {
            note(
                "$/progress",
                json!({"token": "t", "value": {"kind": kind, "n": n}}),
            )
        };
        let (tx, mut rx) = mailbox();
        send(&tx, phase("begin", 0));
        for n in 1..100 {
            send(&tx, phase("report", n));
        }
        send(&tx, phase("end", 100));
        assert_eq!(
            drain(&mut rx),
            vec![phase("begin", 0), phase("report", 99), phase("end", 100)]
        );
    }

    #[test]
    fn droppable_messages_are_capped_but_requests_never_dropped() {
        let (tx, mut rx) = mailbox::<IncomingKey, u32>();
        tx.send(Delivery::Always, 0).unwrap();
        for n in 1..=3_000 {
            tx.send(Delivery::Droppable, n).unwrap();
        }
        tx.send(Delivery::Always, u32::MAX).unwrap();
        assert_eq!(rx.len(), DROPPABLE_CAP + 2);
        let got: Vec<u32> = std::iter::from_fn(|| rx.try_recv()).collect();
        assert_eq!(got[0], 0);
        assert_eq!(got[1], 3_000 - u32::try_from(DROPPABLE_CAP).unwrap() + 1);
        assert_eq!(got[DROPPABLE_CAP], 3_000);
        assert_eq!(got[DROPPABLE_CAP + 1], u32::MAX);
    }

    #[tokio::test]
    async fn recv_waits_for_a_message_and_ends_with_the_last_sender() {
        let (tx, mut rx) = mailbox::<IncomingKey, u32>();
        let tx2 = tx.clone();
        let producer = tokio::spawn(async move {
            tokio::task::yield_now().await;
            tx2.send(Delivery::Always, 7).unwrap();
        });
        assert_eq!(rx.recv().await, Some(7));
        producer.await.unwrap();
        tx.send(Delivery::Always, 8).unwrap();
        drop(tx);
        // Waiting messages still arrive after the senders are gone.
        assert_eq!(rx.recv().await, Some(8));
        assert_eq!(rx.recv().await, None);
    }

    #[test]
    fn sending_to_a_dropped_receiver_fails() {
        let (tx, rx) = mailbox::<IncomingKey, u32>();
        drop(rx);
        assert_eq!(tx.send(Delivery::Always, 1), Err(Disconnected));
    }
}
