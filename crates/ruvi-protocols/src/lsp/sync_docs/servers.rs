//! Servers that start, stop and restart, seen from the files they have open.

use std::path::PathBuf;

use super::super::manager::{ServerDefinition, ServerKey, StartComplete, StartFinished};
use super::Documents;

impl Documents {
    /// Replaces server definitions, aborting in-flight startups and stopping
    /// stale servers concurrently. Waiting questions stay until the editor
    /// announces their files again.
    pub(in crate::lsp) async fn reload(&mut self, definitions: Vec<ServerDefinition>) {
        let stopped = self.manager.set_definitions(definitions).await;
        self.forget_servers(&stopped);
    }

    /// Stops the server called `name` (all when `None`), also while it is
    /// starting. Waiting questions stay, as in [`Self::reload`].
    pub(in crate::lsp) async fn restart(&mut self, name: Option<&str>) {
        let stopped = self
            .manager
            .stop_where(|key| name.is_none_or(|name| key.name == name))
            .await;
        self.forget_servers(&stopped);
    }

    fn forget_servers(&mut self, stopped: &[ServerKey]) {
        for doc in self.pending.values_mut() {
            doc.servers.clear();
        }
        self.open.retain(|_, keys| {
            keys.retain(|key| !stopped.contains(key));
            !keys.is_empty()
        });
        self.published
            .retain(|(_, server), _| !stopped.iter().any(|key| key.name == *server));
    }

    /// Drops the server of `key` when it stopped by itself, and says so.
    pub(in crate::lsp) fn server_ended(&mut self, key: &ServerKey) -> bool {
        let crashed = self.manager.ended(key);
        if crashed {
            self.published
                .retain(|(path, server), _| *server != key.name || !path.starts_with(&key.root));
            self.open.retain(|_, keys| {
                keys.retain(|open| open != key);
                !keys.is_empty()
            });
        }
        crashed
    }

    /// Applies a completed background server startup: sends `didOpen` with
    /// the newest text of every file that waited for it, and answers the
    /// questions that no longer need to wait.
    pub(in crate::lsp) fn finish_start(&mut self, finished: StartFinished) {
        let (key, client) = match self.manager.finish_start(finished) {
            StartComplete::Ignored => return,
            StartComplete::Failed(key) => (key, None),
            StartComplete::Attached(key, client) => (key, Some(client)),
        };
        let waiting: Vec<PathBuf> = self
            .pending
            .iter()
            .filter(|(_, doc)| doc.servers.contains(&key))
            .map(|(path, _)| path.clone())
            .collect();
        for path in waiting {
            if let Some(client) = &client {
                self.attach_started(&path, &key, client);
            }
            if let Some(doc) = self.pending.get_mut(&path) {
                doc.servers.retain(|k| k != &key);
            }
            self.answer_ready(&path);
        }
    }
}
