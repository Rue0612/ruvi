//! What running servers send, and noticing the ones that stop by themselves.

use std::sync::Arc;

use serde_json::{Value, json};

use super::super::client::LspClient;
use super::super::connection::Incoming;
use super::super::mailbox::{self, Delivery, IncomingKey, IncomingReceiver};
use super::{LspManager, ServerKey, default_response};
use crate::jsonrpc::Notification;

/// What happens on a running server's side.
#[derive(Clone, Debug)]
pub enum ServerEvent {
    /// It sent something that needs the editor.
    Message(Incoming),
    /// Its connection ended: it stopped by itself, or was stopped.
    Ended,
}

/// What every running server does, tagged with the server.
pub type ServerEvents = mailbox::Receiver<(ServerKey, IncomingKey), (ServerKey, ServerEvent)>;

pub(super) type EventSender = mailbox::Sender<(ServerKey, IncomingKey), (ServerKey, ServerEvent)>;

/// The notification a server reports its work with.
const PROGRESS: &str = "$/progress";

/// Why a server that stopped by itself doesn't run, for `:lspinfo`.
const STOPPED_BY_ITSELF: &str = "it stopped by itself";

/// The work a server said it began and has not ended yet.
///
/// A server that goes away can't end it any more, and the progress window
/// would show it for ever.
#[derive(Default)]
struct OpenWork(Vec<Value>);

impl OpenWork {
    /// Follows `message`, when it begins or ends some work.
    fn note(&mut self, message: &Incoming) {
        let Incoming::Notification(Notification { method, params }) = message else {
            return;
        };
        if method != PROGRESS {
            return;
        }
        let param = |name: &str| params.as_ref().and_then(|p| p.get(name));
        let (Some(token), Some(kind)) =
            (param("token"), param("value").and_then(|v| v.get("kind")))
        else {
            return;
        };
        self.0.retain(|open| open != token);
        if kind != "end" {
            self.0.push(token.clone());
        }
    }

    /// The messages that end what is left.
    fn ends(self) -> impl Iterator<Item = Incoming> {
        self.0.into_iter().map(|token| {
            Incoming::Notification(Notification {
                method: PROGRESS.to_owned(),
                params: Some(json!({ "token": token, "value": { "kind": "end" } })),
            })
        })
    }
}

impl LspManager {
    /// Adds an already started client (a TCP server, or a test double),
    /// sends it `settings` and starts routing its messages.
    pub fn insert_client(
        &mut self,
        key: ServerKey,
        client: LspClient,
        incoming: IncomingReceiver,
        settings: Option<Value>,
    ) -> Arc<LspClient> {
        if let Some(settings) = &settings {
            let _ = client.notify::<lsp_types::DidChangeConfigurationNotification>(
                &lsp_types::DidChangeConfigurationParams {
                    settings: settings.clone(),
                },
            );
        }
        let client = Arc::new(client);
        self.forward(key.clone(), Arc::clone(&client), incoming, settings);
        self.clients.insert(key, Arc::clone(&client));
        client
    }

    fn forward(
        &self,
        key: ServerKey,
        client: Arc<LspClient>,
        mut incoming: IncomingReceiver,
        settings: Option<Value>,
    ) {
        let events = self.events.clone();
        // Holds only a weak handle so a stopped server's client can drop.
        let weak = Arc::downgrade(&client);
        drop(client);
        tokio::spawn(async move {
            let mut work = OpenWork::default();
            while let Some(message) = incoming.recv().await {
                if let Incoming::Request(req) = &message {
                    let client = weak.upgrade();
                    let answer = client
                        .as_ref()
                        .and_then(|c| c.handle_registration(&req.method, req.params.as_ref()))
                        .or_else(|| default_response(req, settings.as_ref()));
                    if let Some(answer) = answer {
                        if let Some(client) = client {
                            let _ = client.respond(&req.id, answer.as_ref());
                        }
                        continue;
                    }
                }
                work.note(&message);
                let delivery = mailbox::delivery(&message).map(|k| (key.clone(), k));
                let event = (key.clone(), ServerEvent::Message(message));
                if events.send(delivery, event).is_err() {
                    return;
                }
            }
            for end in work.ends() {
                let event = (key.clone(), ServerEvent::Message(end));
                let _ = events.send(Delivery::Always, event);
            }
            let _ = events.send(Delivery::Always, (key, ServerEvent::Ended));
        });
    }

    /// Takes note that the connection of `key`'s server ended. True when it
    /// was running and nobody asked it to stop: it is not started again
    /// until [`Self::forget_failure`] or [`Self::stop_where`].
    pub(in crate::lsp) fn ended(&mut self, key: &ServerKey) -> bool {
        // After a restart, `key` may already be a new server.
        let crashed = self
            .clients
            .get(key)
            .is_some_and(|client| client.connection().is_closed());
        if crashed {
            self.clients.remove(key);
            log::warn!(target: "ruvi::lsp", "{} in {}: {STOPPED_BY_ITSELF}", key.name, key.root.display());
            self.failed
                .insert(key.clone(), STOPPED_BY_ITSELF.to_owned());
        }
        crashed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(token: &Value, kind: &str) -> Incoming {
        Incoming::Notification(Notification {
            method: PROGRESS.to_owned(),
            params: Some(json!({ "token": token, "value": { "kind": kind } })),
        })
    }

    // Why: a server that crashed while indexing left its spinner turning for
    // ever, and the screen was drawn again for each of its frames.
    #[test]
    fn what_a_server_left_open_is_ended_once() {
        let mut work = OpenWork::default();
        for (token, kind) in [
            (json!("index"), "begin"),
            (json!("index"), "report"),
            (json!(7), "begin"),
            (json!("7"), "begin"),
            (json!(7), "end"),
        ] {
            work.note(&progress(&token, kind));
        }
        let ends: Vec<Incoming> = work.ends().collect();
        assert_eq!(
            ends,
            [
                progress(&json!("index"), "end"),
                progress(&json!("7"), "end")
            ]
        );
    }
}
