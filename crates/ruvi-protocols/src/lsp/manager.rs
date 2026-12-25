//! Multi-server routing: which servers run for a file, in which workspace
//! root, and only in trusted workspaces.
//!
//! [`LspManager::attach`] maps `(file, language)` to the servers configured
//! for that language, finds each server's workspace root from its root
//! markers, checks the Workspace Trust gate, and starts the server once per
//! `(server, root)` pair, reusing it for every later file in that root.
//! Messages from all servers arrive in one [`mailbox`] tagged with a
//! [`ServerKey`]; the routine server-to-client requests that need no UI
//! (`workspace/configuration`, `window/workDoneProgress/create`,
//! `client/registerCapability`, ...) are answered automatically, and
//! capability registrations are applied to the server's client.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc as async_mpsc;

use super::client::{ClientOptions, INITIALIZE_TIMEOUT, LspClient, ServerCommand, StartError};
use super::connection::Incoming;
use super::mailbox::{self, IncomingKey, IncomingReceiver};
use super::manager_roots::{ResolvedRoot, StartingServer, resolve_roots, shutdown_all_concurrent};

pub(super) use super::manager_roots::{AttachState, StartComplete, StartFinished};
pub use super::manager_roots::{default_response, find_root};

/// How to start one kind of server (built from Ruvi's server catalog).
#[derive(Clone, Debug, PartialEq)]
pub struct ServerDefinition {
    /// Server name (`rust_analyzer`, ...).
    pub name: String,
    /// Executable and arguments, already resolved by the caller.
    pub command: ServerCommand,
    /// Filetypes the server handles.
    pub languages: Vec<String>,
    /// Files or directories marking the workspace root, nearest first.
    pub root_markers: Vec<String>,
    /// Server-specific `initializationOptions`.
    pub initialization_options: Option<Value>,
    /// Settings served to `workspace/configuration` and sent with
    /// `workspace/didChangeConfiguration` after start (e.g. `{"Lua": {...}}`).
    pub settings: Option<Value>,
}

/// Identifies one running server: its name and workspace root.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ServerKey {
    /// Server name.
    pub name: String,
    /// Workspace root it was started in.
    pub root: PathBuf,
}

/// Decides whether servers may run in a workspace root.
///
/// Language servers execute project code (build scripts, proc macros,
/// `compile_commands.json` toolchains), so they only start in roots the
/// user trusted (`trusted_roots.toml`).
pub trait WorkspaceTrust: Send + Sync {
    /// Whether `root` (or one of its ancestors) is trusted.
    fn is_trusted(&self, root: &Path) -> bool;

    /// Whether no server may ever see `path`, trusted or not, because its
    /// files can change without the user's review (an agent's worktree).
    fn is_off_limits(&self, _path: &Path) -> bool {
        false
    }
}

impl<F: Fn(&Path) -> bool + Send + Sync> WorkspaceTrust for F {
    fn is_trusted(&self, root: &Path) -> bool {
        self(root)
    }
}

/// Messages from every running server, tagged with the server they came from.
pub type ServerEvents = mailbox::Receiver<(ServerKey, IncomingKey), (ServerKey, Incoming)>;

type EventSender = mailbox::Sender<(ServerKey, IncomingKey), (ServerKey, Incoming)>;

/// What [`LspManager::attach`] did for one server.
#[derive(Debug)]
pub enum AttachOutcome {
    /// The server runs for this file (started now or reused).
    Attached(ServerKey, Arc<LspClient>),
    /// The workspace is not trusted; nothing was started. The UI should ask.
    Untrusted(ServerKey),
    /// Nothing may run for this file (see [`WorkspaceTrust::is_off_limits`]);
    /// there is nothing to ask.
    OffLimits(ServerKey),
    /// The server failed to start; it is not retried until
    /// [`LspManager::forget_failure`].
    Failed(ServerKey, String),
}

/// Starts and tracks language servers for open files.
pub struct LspManager {
    definitions: Vec<ServerDefinition>,
    trust: Arc<dyn WorkspaceTrust>,
    clients: HashMap<ServerKey, Arc<LspClient>>,
    starting: HashMap<ServerKey, StartingServer>,
    next_start_id: u64,
    initialize_timeout: Duration,
    failed: HashMap<ServerKey, String>,
    events: EventSender,
}

impl std::fmt::Debug for LspManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LspManager")
            .field("definitions", &self.definitions)
            .field("clients", &self.clients.keys().collect::<Vec<_>>())
            .field("starting", &self.starting.keys().collect::<Vec<_>>())
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl LspManager {
    /// Creates a manager. Returns it with the receiver of every running
    /// server's notifications and requests that need the editor.
    pub fn new(
        definitions: Vec<ServerDefinition>,
        trust: Arc<dyn WorkspaceTrust>,
    ) -> (Self, ServerEvents) {
        let (events, rx) = mailbox::mailbox();
        let manager = Self {
            definitions,
            trust,
            clients: HashMap::new(),
            starting: HashMap::new(),
            next_start_id: 0,
            initialize_timeout: INITIALIZE_TIMEOUT,
            failed: HashMap::new(),
            events,
        };
        (manager, rx)
    }

    #[cfg(test)]
    pub(crate) fn set_initialize_timeout(&mut self, timeout: Duration) {
        self.initialize_timeout = timeout;
    }

    /// Servers configured for `language`.
    pub fn servers_for<'a>(
        &'a self,
        language: &'a str,
    ) -> impl Iterator<Item = &'a ServerDefinition> {
        self.definitions
            .iter()
            .filter(move |d| d.languages.iter().any(|l| l == language))
    }

    /// Configured server definitions.
    #[must_use]
    pub fn definitions(&self) -> &[ServerDefinition] {
        &self.definitions
    }

    /// Position of `key`'s server among the definitions, which is the order
    /// a file's servers are asked in.
    pub(super) fn definition_index(&self, key: &ServerKey) -> Option<usize> {
        self.definitions.iter().position(|d| d.name == key.name)
    }

    /// Running servers.
    pub fn clients(&self) -> impl Iterator<Item = (&ServerKey, &Arc<LspClient>)> {
        self.clients.iter()
    }

    /// Servers that are still starting.
    pub fn starting(&self) -> impl Iterator<Item = &ServerKey> {
        self.starting.keys()
    }

    /// Servers that failed to start, with their error message.
    pub fn failed(&self) -> impl Iterator<Item = (&ServerKey, &str)> {
        self.failed.iter().map(|(k, v)| (k, v.as_str()))
    }

    /// The running server for `key`, if any.
    #[must_use]
    pub fn client(&self, key: &ServerKey) -> Option<&Arc<LspClient>> {
        self.clients.get(key)
    }

    /// Starts (or reuses) every server for `language` that applies to
    /// `file`. Must run inside a tokio runtime.
    ///
    /// A file inside the root of an already running server of the same kind
    /// reuses it, even when a nearer root marker exists, so one Cargo
    /// workspace gets one rust-analyzer. Not across repositories: a clone or
    /// worktree inside the project needs its own trust.
    pub async fn attach(&mut self, file: &Path, language: &str) -> Vec<AttachOutcome> {
        let resolved = self.resolve_for(file, language).await;
        let mut outcomes = Vec::new();
        for item in resolved {
            let ResolvedRoot {
                def,
                key,
                reusable_running,
                ..
            } = item;
            if self.trust.is_off_limits(file) || self.trust.is_off_limits(&key.root) {
                outcomes.push(AttachOutcome::OffLimits(key));
                continue;
            }
            if let Some(running_key) = reusable_running
                && let Some(client) = self.clients.get(&running_key)
            {
                outcomes.push(AttachOutcome::Attached(running_key, Arc::clone(client)));
                continue;
            }
            if !self.trust.is_trusted(&key.root) {
                outcomes.push(AttachOutcome::Untrusted(key));
                continue;
            }
            if let Some(reason) = self.failed.get(&key) {
                outcomes.push(AttachOutcome::Failed(key, reason.clone()));
                continue;
            }
            match self.start(&def, &key).await {
                Ok(client) => outcomes.push(AttachOutcome::Attached(key, client)),
                Err(err) => {
                    let reason = err.to_string();
                    tracing::warn!(target: "ruvi::lsp", "{} in {}: {reason}", key.name, key.root.display());
                    self.failed.insert(key.clone(), reason.clone());
                    outcomes.push(AttachOutcome::Failed(key, reason));
                }
            }
        }
        outcomes
    }

    /// Resolves roots off the async thread, enforces trust, reuses running or
    /// in-flight servers, and spawns any needed server startups in the
    /// background without awaiting `initialize`.
    pub(super) async fn start_attach(
        &mut self,
        file: &Path,
        language: &str,
        start_tx: &async_mpsc::UnboundedSender<StartFinished>,
    ) -> Vec<AttachState> {
        let resolved = self.resolve_for(file, language).await;
        let mut outcomes = Vec::new();
        for item in resolved {
            let ResolvedRoot {
                def,
                key,
                reusable_running,
                reusable_starting,
            } = item;
            if self.trust.is_off_limits(file) || self.trust.is_off_limits(&key.root) {
                outcomes.push(AttachState::OffLimits(key));
                continue;
            }
            if let Some(running_key) = reusable_running
                && let Some(client) = self.clients.get(&running_key)
            {
                outcomes.push(AttachState::Attached(running_key, Arc::clone(client)));
                continue;
            }
            if let Some(starting_key) = reusable_starting
                && self.starting.contains_key(&starting_key)
            {
                outcomes.push(AttachState::Starting(starting_key));
                continue;
            }
            if !self.trust.is_trusted(&key.root) {
                outcomes.push(AttachState::Untrusted(key));
                continue;
            }
            if self.failed.contains_key(&key) {
                outcomes.push(AttachState::Failed);
                continue;
            }
            if self.starting.contains_key(&key) {
                outcomes.push(AttachState::Starting(key));
                continue;
            }
            self.spawn_background(&def, &key, start_tx.clone());
            outcomes.push(AttachState::Starting(key));
        }
        outcomes
    }

    async fn resolve_for(&self, file: &Path, language: &str) -> Vec<ResolvedRoot> {
        let definitions: Vec<ServerDefinition> = self.servers_for(language).cloned().collect();
        if definitions.is_empty() {
            return Vec::new();
        }
        let running: Vec<ServerKey> = self.clients.keys().cloned().collect();
        let starting: Vec<ServerKey> = self.starting.keys().cloned().collect();
        resolve_roots(file.to_path_buf(), definitions, running, starting).await
    }

    fn spawn_background(
        &mut self,
        def: &ServerDefinition,
        key: &ServerKey,
        start_tx: async_mpsc::UnboundedSender<StartFinished>,
    ) {
        self.next_start_id += 1;
        let id = self.next_start_id;
        let command = def.command.clone();
        let options = ClientOptions {
            server_name: def.name.clone(),
            root: key.root.clone(),
            initialization_options: def.initialization_options.clone(),
        };
        let settings = def.settings.clone();
        let timeout = self.initialize_timeout;
        let task_key = key.clone();
        let handle = tokio::spawn(async move {
            let result = LspClient::spawn_with_timeout(&command, options, timeout).await;
            let _ = start_tx.send(StartFinished {
                id,
                key: task_key,
                settings,
                result,
            });
        });
        self.starting.insert(
            key.clone(),
            StartingServer {
                id,
                abort: handle.abort_handle(),
            },
        );
    }

    /// Registers a completed background startup, or ignores it if cancelled.
    pub(super) fn finish_start(&mut self, finished: StartFinished) -> StartComplete {
        let active = self
            .starting
            .get(&finished.key)
            .is_some_and(|entry| entry.id == finished.id);
        if !active {
            // Cancelled by reload or shutdown; dropping `finished.result`
            // terminates any child process via `kill_on_drop(true)`.
            return StartComplete::Ignored;
        }
        self.starting.remove(&finished.key);
        match finished.result {
            Ok((client, incoming)) => {
                let client =
                    self.insert_client(finished.key.clone(), client, incoming, finished.settings);
                StartComplete::Attached(finished.key, client)
            }
            Err(err) => {
                let reason = err.to_string();
                tracing::warn!(
                    target: "ruvi::lsp",
                    "{} in {}: {reason}",
                    finished.key.name,
                    finished.key.root.display(),
                );
                self.failed.insert(finished.key.clone(), reason);
                StartComplete::Failed(finished.key)
            }
        }
    }

    async fn start(
        &mut self,
        def: &ServerDefinition,
        key: &ServerKey,
    ) -> Result<Arc<LspClient>, StartError> {
        let options = ClientOptions {
            server_name: def.name.clone(),
            root: key.root.clone(),
            initialization_options: def.initialization_options.clone(),
        };
        let (client, incoming) =
            LspClient::spawn_with_timeout(&def.command, options, self.initialize_timeout).await?;
        Ok(self.insert_client(key.clone(), client, incoming, def.settings.clone()))
    }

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
            let _ = client.notify::<lsp_types::notification::DidChangeConfiguration>(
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
            while let Some(message) = incoming.recv().await {
                if let Incoming::Request(req) = &message {
                    let client = weak.upgrade();
                    let answer = client
                        .as_ref()
                        .and_then(|c| c.handle_registration(&req.method, req.params.as_ref()))
                        .or_else(|| default_response(req, settings.as_ref()));
                    if let Some(answer) = answer {
                        if let Some(client) = client {
                            let _ = client.respond(req.id.clone(), answer);
                        }
                        continue;
                    }
                }
                let delivery = mailbox::delivery(&message).map(|k| (key.clone(), k));
                if events.send(delivery, (key.clone(), message)).is_err() {
                    break;
                }
            }
        });
    }

    /// Replaces the server definitions (a server was installed, updated,
    /// removed or rolled back).
    ///
    /// Running servers whose definition is gone or changed are stopped and
    /// returned, so the next [`attach`](Self::attach) starts the new
    /// version. Servers that did not change keep running. Every earlier
    /// start failure is forgotten: the program may exist now.
    pub async fn set_definitions(&mut self, definitions: Vec<ServerDefinition>) -> Vec<ServerKey> {
        self.abort_starting();
        let stale: Vec<ServerKey> = self
            .clients
            .keys()
            .filter(|key| !definitions.iter().any(|d| self.is_current(key, d)))
            .cloned()
            .collect();
        let stale_clients: Vec<Arc<LspClient>> = stale
            .iter()
            .filter_map(|key| self.clients.remove(key))
            .collect();
        shutdown_all_concurrent(stale_clients).await;
        self.definitions = definitions;
        self.failed.clear();
        stale
    }

    /// Whether `def` is what the running server `key` was started from.
    fn is_current(&self, key: &ServerKey, def: &ServerDefinition) -> bool {
        key.name == def.name && self.definitions.iter().any(|old| old == def)
    }

    /// Allows a server that failed to start in `key.root` to be tried again.
    pub fn forget_failure(&mut self, key: &ServerKey) {
        self.failed.remove(key);
    }

    /// Stops the servers that `chosen` picks, running or still starting, and
    /// forgets their failed starts. Returns the ones that were running.
    pub async fn stop_where(&mut self, chosen: impl Fn(&ServerKey) -> bool) -> Vec<ServerKey> {
        for (_, starting) in self.starting.extract_if(|key, _| chosen(key)) {
            starting.abort.abort();
        }
        self.failed.retain(|key, _| !chosen(key));
        let (stopped, clients): (Vec<_>, Vec<_>) =
            self.clients.extract_if(|key, _| chosen(key)).unzip();
        shutdown_all_concurrent(clients).await;
        stopped
    }

    /// Stops every server and cancels in-flight startups (on quit).
    pub async fn stop_all(&mut self) {
        self.stop_where(|_| true).await;
    }

    fn abort_starting(&mut self) {
        for (_, starting) in self.starting.drain() {
            starting.abort.abort();
        }
    }
}
