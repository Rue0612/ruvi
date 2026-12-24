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

use serde_json::Value;

use super::client::{ClientOptions, LspClient, ServerCommand, StartError};
use super::connection::Incoming;
use super::mailbox::{self, IncomingKey, IncomingReceiver};
use crate::jsonrpc::{Request, ResponseError, error_codes};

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
    failed: HashMap<ServerKey, String>,
    events: EventSender,
}

impl std::fmt::Debug for LspManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LspManager")
            .field("definitions", &self.definitions)
            .field("clients", &self.clients.keys().collect::<Vec<_>>())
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
            failed: HashMap::new(),
            events,
        };
        (manager, rx)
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

    /// Running servers.
    pub fn clients(&self) -> impl Iterator<Item = (&ServerKey, &Arc<LspClient>)> {
        self.clients.iter()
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
        let definitions: Vec<ServerDefinition> = self.servers_for(language).cloned().collect();
        let mut outcomes = Vec::new();
        for def in definitions {
            let key = ServerKey {
                name: def.name.clone(),
                root: find_root(file, &def.root_markers),
            };
            if self.trust.is_off_limits(file) || self.trust.is_off_limits(&key.root) {
                outcomes.push(AttachOutcome::OffLimits(key));
                continue;
            }
            let running = self
                .clients
                .iter()
                .filter(|(running, _)| {
                    running.name == def.name
                        && file.starts_with(&running.root)
                        && repository_of(file) == repository_of(&running.root)
                })
                .max_by_key(|(key, _)| key.root.components().count());
            if let Some((key, client)) = running {
                outcomes.push(AttachOutcome::Attached(key.clone(), Arc::clone(client)));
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
        let (client, incoming) = LspClient::spawn(&def.command, options).await?;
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
        let stale: Vec<ServerKey> = self
            .clients
            .keys()
            .filter(|key| !definitions.iter().any(|d| self.is_current(key, d)))
            .cloned()
            .collect();
        for key in &stale {
            self.stop(key).await;
        }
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

    /// Stops one server.
    pub async fn stop(&mut self, key: &ServerKey) {
        if let Some(client) = self.clients.remove(key) {
            shutdown_shared(client).await;
        }
    }

    /// Stops every server (on quit).
    pub async fn stop_all(&mut self) {
        let clients: Vec<Arc<LspClient>> = self.clients.drain().map(|(_, c)| c).collect();
        for client in clients {
            shutdown_shared(client).await;
        }
    }
}

async fn shutdown_shared(client: Arc<LspClient>) {
    match Arc::try_unwrap(client) {
        Ok(client) => client.shutdown().await,
        // Someone still holds it (an in-flight request); dropping the last
        // handle kills the process.
        Err(client) => {
            let _ = client.notify::<lsp_types::notification::Exit>(&());
        }
    }
}

/// The workspace root for `file`: the nearest ancestor directory holding one
/// of `markers`, else the nearest `.git` root, else the file's directory.
///
/// A `Cargo.toml` marker climbs further to the enclosing Cargo workspace
/// (the outermost `Cargo.toml` with a `[workspace]` table), like
/// nvim-lspconfig's `cargo metadata` lookup, so member crates share one
/// rust-analyzer.
///
/// The root is never above the file's own git repository, so a clone or
/// worktree inside another project cannot borrow that project's trust.
#[must_use]
pub fn find_root(file: &Path, markers: &[String]) -> PathBuf {
    let start = start_dir(file);
    let repository = repository_of(file);
    let ancestors = || {
        start
            .ancestors()
            .take_while(|dir| repository.is_none_or(|top| dir.starts_with(top)))
    };
    let nearest = ancestors().find(|dir| markers.iter().any(|m| dir.join(m).exists()));
    if let Some(dir) = nearest {
        if markers.iter().any(|m| m == "Cargo.toml") && dir.join("Cargo.toml").is_file() {
            let workspace = ancestors().filter(|d| is_cargo_workspace(d)).last();
            return workspace.unwrap_or(dir).to_path_buf();
        }
        return dir.to_path_buf();
    }
    repository.unwrap_or(start).to_path_buf()
}

/// `path` when it is a directory, else the directory it is in.
fn start_dir(path: &Path) -> &Path {
    if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    }
}

/// The nearest directory at or above `path` with a `.git` in it.
fn repository_of(path: &Path) -> Option<&Path> {
    start_dir(path)
        .ancestors()
        .find(|dir| dir.join(".git").exists())
}

fn is_cargo_workspace(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("Cargo.toml"))
        .is_ok_and(|text| text.lines().any(|l| l.trim() == "[workspace]"))
}

/// Answers for server-to-client requests that need no UI.
///
/// `workspace/configuration` is answered from the server's `settings`:
/// each item's dotted `section` (`Lua.workspace`) is looked up in it, an
/// item without a section gets all of it, and anything missing is `null`.
/// Returns `None` for requests the editor must handle itself
/// (`workspace/applyEdit`, `window/showMessageRequest`, ...).
#[must_use]
pub fn default_response(
    req: &Request,
    settings: Option<&Value>,
) -> Option<Result<Value, ResponseError>> {
    match req.method.as_str() {
        "workspace/configuration" => {
            let items = req
                .params
                .as_ref()
                .and_then(|p| p.get("items"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let answers = items
                .iter()
                .map(|item| {
                    let Some(settings) = settings else {
                        return Value::Null;
                    };
                    match item.get("section").and_then(Value::as_str) {
                        None | Some("") => settings.clone(),
                        Some(section) => section
                            .split('.')
                            .try_fold(settings, |v, part| v.get(part))
                            .cloned()
                            .unwrap_or(Value::Null),
                    }
                })
                .collect();
            Some(Ok(Value::Array(answers)))
        }
        "window/workDoneProgress/create"
        | "client/registerCapability"
        | "client/unregisterCapability"
        | "workspace/diagnostic/refresh"
        | "workspace/semanticTokens/refresh"
        | "workspace/inlayHint/refresh"
        | "workspace/codeLens/refresh"
        | "workspace/foldingRange/refresh" => Some(Ok(Value::Null)),
        "workspace/workspaceFolders" => Some(Ok(Value::Null)),
        method if method.starts_with("$/") => Some(Err(ResponseError::new(
            error_codes::METHOD_NOT_FOUND,
            format!("{method} is not supported"),
        ))),
        _ => None,
    }
}
