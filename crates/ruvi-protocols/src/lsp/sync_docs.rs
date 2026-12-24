//! Open and pending document tracking for the LSP sync loop.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lsp_types::{Diagnostic, PublishDiagnosticsParams, TextDocumentSyncKind};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;
use tokio::sync::mpsc as async_mpsc;

use super::complete::{self, CompletionRequest};
use super::manager::{
    AttachState, LspManager, ServerDefinition, ServerKey, StartComplete, StartFinished,
};
use super::navigate::{self, NavRequest};
use super::refactor::{self, RefactorRequest};
use super::sync::Notifier;
use super::sync_types::{
    DiagnosticsUpdate, DocUpdate, SyncCommand, SyncNotice, absolute, content_changes, full_text,
    latest_text_from_changes,
};
use super::uri::{path_to_uri, uri_to_path};

/// A request for a file that arrived while its first server was still starting.
enum PendingRequest {
    Nav(NavRequest, Notifier),
    Completion(CompletionRequest, Notifier),
    Refactor(Box<RefactorRequest>, Notifier),
}

/// Latest buffer snapshot for an open file awaiting one or more starting servers.
struct PendingDoc {
    language: String,
    version: BufferVersion,
    text: Rope,
    servers: Vec<ServerKey>,
    /// Requests queued until a server attaches (or startup fails/cancels).
    pending_requests: Vec<PendingRequest>,
}

/// Open documents and the servers each one is attached to (or awaiting).
pub(super) struct Documents {
    pub(super) manager: LspManager,
    start_tx: async_mpsc::UnboundedSender<StartFinished>,
    open: HashMap<PathBuf, Vec<ServerKey>>,
    pending: HashMap<PathBuf, PendingDoc>,
    /// The buffer version the servers last heard for each open file.
    versions: HashMap<PathBuf, BufferVersion>,
    /// The newest diagnostics each server published per open file, kept to
    /// tell code action requests which problems the cursor is on.
    published: HashMap<(PathBuf, String), Vec<Diagnostic>>,
    /// Servers refused for an untrusted root since the last drain.
    pub(super) untrusted: Vec<ServerKey>,
    /// Servers refused for off-limits files since the last drain.
    pub(super) off_limits: Vec<ServerKey>,
}

impl Documents {
    #[cfg(test)]
    pub(super) fn new(manager: LspManager) -> Self {
        let (start_tx, _rx) = async_mpsc::unbounded_channel();
        Self::with_start_sender(manager, start_tx)
    }

    pub(super) fn with_start_sender(
        manager: LspManager,
        start_tx: async_mpsc::UnboundedSender<StartFinished>,
    ) -> Self {
        Self {
            manager,
            start_tx,
            open: HashMap::new(),
            pending: HashMap::new(),
            versions: HashMap::new(),
            published: HashMap::new(),
            untrusted: Vec::new(),
            off_limits: Vec::new(),
        }
    }

    pub(super) async fn handle(&mut self, command: SyncCommand) {
        match command {
            SyncCommand::Open {
                path,
                language,
                version,
                text,
            } => self.open(path, &language, version, &text).await,
            SyncCommand::Change {
                path,
                version,
                update,
            } => self.handle_change(&path, version, &update),
            SyncCommand::Save { path, text } => self.handle_save(&path, &text),
            SyncCommand::Close { path } => self.handle_close(&path),
            // Handled by `run`, which needs the notice channel.
            SyncCommand::Nav(_)
            | SyncCommand::Completion(_)
            | SyncCommand::Refactor(_)
            | SyncCommand::Reload(_) => {}
        }
    }

    /// Replaces server definitions, aborting in-flight startups and stopping
    /// stale servers concurrently.
    pub(super) async fn reload(&mut self, definitions: Vec<ServerDefinition>) {
        let pending: Vec<PendingDoc> = self.pending.drain().map(|(_, doc)| doc).collect();
        for doc in pending {
            self.flush_pending_requests(doc.pending_requests, &[]);
        }
        let stale = self.manager.set_definitions(definitions).await;
        if !stale.is_empty() {
            for keys in self.open.values_mut() {
                keys.retain(|key| !stale.contains(key));
            }
            self.open.retain(|_, keys| !keys.is_empty());
        }
    }

    /// Applies a completed background server startup and sends `didOpen` with
    /// the latest buffered snapshot for every still-open pending document.
    pub(super) fn finish_start(&mut self, finished: StartFinished) {
        match self.manager.finish_start(finished) {
            StartComplete::Ignored => {}
            StartComplete::Failed(key) => {
                self.drop_pending_key(&key);
            }
            StartComplete::Attached(key, client) => {
                let waiting: Vec<PathBuf> = self
                    .pending
                    .iter()
                    .filter(|(_, doc)| doc.servers.contains(&key))
                    .map(|(path, _)| path.clone())
                    .collect();
                for path in waiting {
                    let Some(doc) = self.pending.get_mut(&path) else {
                        continue;
                    };
                    let language = doc.language.clone();
                    let version = doc.version;
                    let text = doc.text.to_string();
                    let deferred = std::mem::take(&mut doc.pending_requests);
                    doc.servers.retain(|k| k != &key);
                    let done = doc.servers.is_empty();
                    if done {
                        self.pending.remove(&path);
                    }
                    let Some(uri) = path_to_uri(&path) else {
                        self.flush_pending_requests(deferred, &[]);
                        continue;
                    };
                    if client.did_open(uri, &language, version, text).is_ok() {
                        let keys = self.open.entry(path.clone()).or_default();
                        if !keys.contains(&key) {
                            keys.push(key.clone());
                        }
                        self.versions.entry(path.clone()).or_insert(version);
                        if !deferred.is_empty() {
                            let clients = self.attached_clients(&path);
                            self.flush_pending_requests(deferred, &clients);
                        }
                    } else if done {
                        self.flush_pending_requests(deferred, &[]);
                    } else if let Some(doc) = self.pending.get_mut(&path) {
                        doc.pending_requests = deferred;
                    }
                }
            }
        }
    }

    fn drop_pending_key(&mut self, key: &ServerKey) {
        let mut finished = Vec::new();
        for (path, doc) in &mut self.pending {
            doc.servers.retain(|k| k != key);
            if doc.servers.is_empty() {
                finished.push(path.clone());
            }
        }
        for path in finished {
            if let Some(doc) = self.pending.remove(&path) {
                self.flush_pending_requests(doc.pending_requests, &[]);
            }
        }
    }

    fn flush_pending_requests(
        &self,
        requests: Vec<PendingRequest>,
        clients: &[std::sync::Arc<super::LspClient>],
    ) {
        for req in requests {
            match req {
                PendingRequest::Nav(request, notices) => {
                    spawn_nav(clients.to_vec(), request, &notices);
                }
                PendingRequest::Completion(request, notices) => {
                    spawn_completion(clients.to_vec(), request, &notices);
                }
                PendingRequest::Refactor(request, notices) => {
                    self.spawn_refactor(clients.to_vec(), request, &notices);
                }
            }
        }
    }

    /// Starts answering `request` in the background; the reply goes out as a
    /// [`SyncNotice::Nav`] (also when no server is attached to the file).
    pub(super) fn navigate(&mut self, request: NavRequest, notices: &Notifier) {
        let clients = self.attached_clients(&request.path);
        if clients.is_empty()
            && let Some(abs) = absolute(&request.path)
            && let Some(doc) = self.pending.get_mut(&abs)
        {
            doc.pending_requests
                .push(PendingRequest::Nav(request, notices.clone()));
            return;
        }
        spawn_nav(clients, request, notices);
    }

    /// Starts answering a completion request in the background; the reply
    /// goes out as a [`SyncNotice::Completion`] (also when no server is
    /// attached to the file). If the file has no attached servers yet while
    /// its server is still initializing, defers the request until startup
    /// finishes so completion is not permanently marked unsupported.
    pub(super) fn complete(&mut self, request: CompletionRequest, notices: &Notifier) {
        let clients = self.attached_clients(&request.path);
        if clients.is_empty()
            && let Some(abs) = absolute(&request.path)
            && let Some(doc) = self.pending.get_mut(&abs)
        {
            doc.pending_requests
                .retain(|r| !matches!(r, PendingRequest::Completion(..)));
            doc.pending_requests
                .push(PendingRequest::Completion(request, notices.clone()));
            return;
        }
        spawn_completion(clients, request, notices);
    }

    /// Starts answering a rename or code action request in the background;
    /// the reply goes out as a [`SyncNotice::Refactor`] (also when no server
    /// is attached to the file).
    pub(super) fn refactor(&mut self, request: Box<RefactorRequest>, notices: &Notifier) {
        let clients = self.attached_clients(&request.path);
        if clients.is_empty()
            && let Some(abs) = absolute(&request.path)
            && let Some(doc) = self.pending.get_mut(&abs)
        {
            doc.pending_requests
                .push(PendingRequest::Refactor(request, notices.clone()));
            return;
        }
        self.spawn_refactor(clients, request, notices);
    }

    fn spawn_refactor(
        &self,
        clients: Vec<std::sync::Arc<super::LspClient>>,
        mut request: Box<RefactorRequest>,
        notices: &Notifier,
    ) {
        let path = absolute(&request.path);
        request.versions.clone_from(&self.versions);
        request.diagnostics = self
            .published
            .iter()
            .filter(|((file, _), _)| Some(file) == path.as_ref())
            .map(|((_, server), items)| (server.clone(), items.clone()))
            .collect();
        let notices = notices.clone();
        tokio::spawn(async move {
            let reply = refactor::run(clients, *request).await;
            notices.send(SyncNotice::Refactor(reply));
        });
    }

    fn attached_clients(&self, path: &Path) -> Vec<std::sync::Arc<super::LspClient>> {
        absolute(path)
            .and_then(|abs| self.open.get(&abs))
            .map(|keys| {
                keys.iter()
                    .filter_map(|key| self.manager.client(key).cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A `publishDiagnostics` from `key` for a file that is open.
    pub(super) fn diagnostics(
        &mut self,
        key: &ServerKey,
        params: Option<serde_json::Value>,
    ) -> Option<DiagnosticsUpdate> {
        let params: PublishDiagnosticsParams = serde_json::from_value(params?).ok()?;
        let path = absolute(&uri_to_path(&params.uri)?)?;
        if !self.open.get(&path).is_some_and(|keys| keys.contains(key)) {
            return None;
        }
        let version = match params.version {
            Some(v) => BufferVersion(u64::try_from(v).ok()?),
            None => *self.versions.get(&path)?,
        };
        let encoding = self.manager.client(key)?.position_encoding();
        self.published
            .insert((path.clone(), key.name.clone()), params.diagnostics.clone());
        Some(DiagnosticsUpdate {
            path,
            server: key.name.clone(),
            version,
            encoding,
            items: params.diagnostics,
        })
    }

    async fn open(&mut self, path: PathBuf, language: &str, version: BufferVersion, text: &Rope) {
        let Some(path) = absolute(&path) else { return };
        if self.open.contains_key(&path) {
            self.each(&path, super::client::LspClient::did_close);
            self.open.remove(&path);
        }
        if let Some(old) = self.pending.remove(&path) {
            self.flush_pending_requests(old.pending_requests, &[]);
        }
        let Some(uri) = path_to_uri(&path) else {
            return;
        };
        let mut keys = Vec::new();
        let mut pending_keys = Vec::new();
        for outcome in self
            .manager
            .start_attach(&path, language, &self.start_tx)
            .await
        {
            match outcome {
                AttachState::Attached(key, client) => {
                    if client
                        .did_open(uri.clone(), language, version, text.to_string())
                        .is_ok()
                    {
                        keys.push(key);
                    }
                }
                AttachState::Starting(key) => {
                    if !pending_keys.contains(&key) {
                        pending_keys.push(key);
                    }
                }
                AttachState::Untrusted(key) => {
                    tracing::info!(target: "ruvi::lsp", "{} not started: {} is not trusted", key.name, key.root.display());
                    self.untrusted.push(key);
                }
                AttachState::OffLimits(key) => {
                    tracing::info!(target: "ruvi::lsp", "{} not started: {} is off limits", key.name, key.root.display());
                    self.off_limits.push(key);
                }
                AttachState::Failed => {}
            }
        }
        if !keys.is_empty() {
            self.versions.insert(path.clone(), version);
            self.open.insert(path.clone(), keys);
        }
        if !pending_keys.is_empty() {
            self.versions.insert(path.clone(), version);
            self.pending.insert(
                path,
                PendingDoc {
                    language: language.to_owned(),
                    version,
                    text: text.clone(),
                    servers: pending_keys,
                    pending_requests: Vec::new(),
                },
            );
        }
    }

    fn handle_change(&mut self, path: &Path, version: BufferVersion, update: &DocUpdate) {
        if let Some(abs) = absolute(path) {
            self.versions.insert(abs.clone(), version);
            if let Some(pending) = self.pending.get_mut(&abs) {
                pending.version = version;
                match update {
                    DocUpdate::Full(text) => pending.text = text.clone(),
                    DocUpdate::Incremental(changes) => {
                        if let Some(next) = latest_text_from_changes(changes) {
                            pending.text = next;
                        }
                    }
                }
            }
        }
        self.change(path, version, update);
    }

    fn handle_save(&mut self, path: &Path, text: &Rope) {
        if let Some(abs) = absolute(path)
            && let Some(pending) = self.pending.get_mut(&abs)
        {
            pending.text = text.clone();
        }
        self.each(path, |client, uri| client.did_save(uri, text));
    }

    fn handle_close(&mut self, path: &Path) {
        self.each(path, super::client::LspClient::did_close);
        let key_path = absolute(path).unwrap_or_else(|| path.to_path_buf());
        self.open.remove(&key_path);
        if let Some(doc) = self.pending.remove(&key_path) {
            self.flush_pending_requests(doc.pending_requests, &[]);
        }
        self.versions.remove(&key_path);
        self.published.retain(|(file, _), _| *file != key_path);
    }

    fn change(&self, path: &Path, version: BufferVersion, update: &DocUpdate) {
        let Some(path) = absolute(path) else { return };
        self.each(&path, |client, uri| {
            let events = match (client.change_kind(), update) {
                (TextDocumentSyncKind::NONE, _) => return Ok(()),
                (TextDocumentSyncKind::INCREMENTAL, DocUpdate::Incremental(changes)) => {
                    content_changes(changes, client.position_encoding())
                }
                (_, DocUpdate::Full(text)) => vec![full_text(text)],
                // A server that wants full text: send the text after the last change.
                (_, DocUpdate::Incremental(changes)) => {
                    let text = latest_text_from_changes(changes).unwrap_or_default();
                    vec![full_text(&text)]
                }
            };
            client.did_change(uri, version, events)
        });
    }

    /// Runs `f` on every server the document is attached to.
    fn each<F>(&self, path: &Path, f: F)
    where
        F: Fn(&super::LspClient, lsp_types::Uri) -> Result<(), super::RequestError>,
    {
        let Some(path) = absolute(path) else { return };
        let Some(keys) = self.open.get(&path) else {
            return;
        };
        let Some(uri) = path_to_uri(&path) else {
            return;
        };
        for key in keys {
            if let Some(client) = self.manager.client(key)
                && let Err(err) = f(client, uri.clone())
            {
                tracing::debug!(target: "ruvi::lsp", "{}: {err}", key.name);
            }
        }
    }
}

fn spawn_nav(
    clients: Vec<std::sync::Arc<super::LspClient>>,
    request: NavRequest,
    notices: &Notifier,
) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = navigate::run(clients, request).await;
        notices.send(SyncNotice::Nav(reply));
    });
}

fn spawn_completion(
    clients: Vec<std::sync::Arc<super::LspClient>>,
    request: CompletionRequest,
    notices: &Notifier,
) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = complete::run(clients, request).await;
        notices.send(SyncNotice::Completion(reply));
    });
}
