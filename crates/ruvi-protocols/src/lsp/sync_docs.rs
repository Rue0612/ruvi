//! Open and pending document tracking for the LSP sync loop.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lsp_types::{Diagnostic, PublishDiagnosticsParams, TextDocumentSyncKind};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;
use tokio::sync::mpsc as async_mpsc;

use super::LspClient;
use super::complete::{self, CompletionRequest};
use super::manager::{
    AttachState, LspManager, ServerDefinition, ServerKey, StartComplete, StartFinished,
};
use super::navigate::{self, NavRequest};
use super::refactor::{self, RefactorRequest};
use super::sync::Notifier;
use super::sync_pending::{PendingDoc, Question};
use super::sync_status::LspStatus;
use super::sync_types::{
    DiagnosticsUpdate, DocUpdate, SyncCommand, SyncNotice, absolute, content_changes,
    encode_did_change_full, encode_did_open, encode_did_save, latest_text_from_changes,
};
use super::uri::{path_to_uri, uri_to_path};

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
    /// Every server refused for an untrusted root, for [`Self::status`].
    seen_untrusted: BTreeSet<ServerKey>,
    /// Every server refused for off-limits files, for [`Self::status`].
    seen_off_limits: BTreeSet<ServerKey>,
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
            seen_untrusted: BTreeSet::new(),
            seen_off_limits: BTreeSet::new(),
        }
    }

    /// The servers' state for `:lspinfo`.
    pub(super) fn status(&self) -> LspStatus {
        LspStatus::snapshot(
            &self.manager,
            &self.open,
            &self.seen_untrusted,
            &self.seen_off_limits,
        )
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
            | SyncCommand::Reload(_)
            | SyncCommand::Restart(_) => {}
        }
    }

    /// Replaces server definitions, aborting in-flight startups and stopping
    /// stale servers concurrently. Waiting questions stay until the editor
    /// announces their files again.
    pub(super) async fn reload(&mut self, definitions: Vec<ServerDefinition>) {
        let stopped = self.manager.set_definitions(definitions).await;
        self.forget_servers(&stopped);
    }

    /// Stops the server called `name` (all when `None`), also while it is
    /// starting. Waiting questions stay, as in [`Self::reload`].
    pub(super) async fn restart(&mut self, name: Option<&str>) {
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

    /// Applies a completed background server startup: sends `didOpen` with
    /// the newest text of every file that waited for it, and answers the
    /// questions that no longer need to wait.
    pub(super) fn finish_start(&mut self, finished: StartFinished) {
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

    /// Opens the waiting file `path` on `client`. A file's servers keep the
    /// order of the definitions, whichever starts first: the first one that
    /// can answers.
    fn attach_started(&mut self, path: &Path, key: &ServerKey, client: &LspClient) {
        let (Some(doc), Some(uri)) = (self.pending.get(path), path_to_uri(path)) else {
            return;
        };
        let opened = client.did_open(uri, &doc.language, doc.version, doc.text.to_string());
        if opened.is_err() {
            return;
        }
        self.versions
            .entry(path.to_path_buf())
            .or_insert(doc.version);
        let keys = self.open.entry(path.to_path_buf()).or_default();
        if !keys.contains(key) {
            keys.push(key.clone());
            keys.sort_by_key(|k| self.manager.definition_index(k));
        }
    }

    /// Answers the questions about `path` that do not need to wait any more:
    /// all of them once every server of the file started or failed.
    fn answer_ready(&mut self, path: &Path) {
        let clients = self.attached_clients(path);
        let Some(doc) = self.pending.get_mut(path) else {
            return;
        };
        let all_started = doc.servers.is_empty();
        let (ready, waiting) = std::mem::take(&mut doc.questions)
            .into_iter()
            .partition(|q| all_started || q.answerable_by(&clients));
        doc.questions = waiting;
        if all_started {
            self.pending.remove(path);
        }
        self.answer(ready, &clients);
    }

    fn answer(&self, questions: Vec<Question>, clients: &[Arc<LspClient>]) {
        for question in questions {
            match question {
                Question::Nav(request, notices) => {
                    spawn_nav(clients.to_vec(), request, &notices);
                }
                Question::Completion(request, notices) => {
                    spawn_completion(clients.to_vec(), request, &notices);
                }
                Question::Refactor(request, notices) => {
                    self.spawn_refactor(clients.to_vec(), request, &notices);
                }
            }
        }
    }

    /// Answers `question` in the background, also when no server is attached
    /// to the file. While servers of the file are starting, it may wait for
    /// them ([`Question::answerable_by`]).
    pub(super) fn ask(&mut self, question: Question) {
        let clients = self.attached_clients(question.path());
        if !question.answerable_by(&clients)
            && let Some(path) = absolute(question.path())
            && let Some(doc) = self.pending.get_mut(&path)
        {
            doc.queue(question);
            return;
        }
        self.answer(vec![question], &clients);
    }

    fn spawn_refactor(
        &self,
        clients: Vec<Arc<LspClient>>,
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

    fn attached_clients(&self, path: &Path) -> Vec<Arc<LspClient>> {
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
            self.each(&path, LspClient::did_close);
            self.open.remove(&path);
        }
        let questions = self
            .pending
            .remove(&path)
            .map(|doc| doc.questions)
            .unwrap_or_default();
        let Some(uri) = path_to_uri(&path) else {
            return;
        };
        let mut keys = Vec::new();
        let mut pending_keys = Vec::new();
        let mut open_frame: Option<Arc<[u8]>> = None;
        for outcome in self
            .manager
            .start_attach(&path, language, &self.start_tx)
            .await
        {
            match outcome {
                AttachState::Attached(key, client) => {
                    let frame = open_frame
                        .get_or_insert_with(|| encode_did_open(&uri, language, version, text));
                    if client
                        .did_open_raw(uri.clone(), version, Arc::clone(frame))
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
                    self.seen_untrusted.insert(key.clone());
                    self.untrusted.push(key);
                }
                AttachState::OffLimits(key) => {
                    tracing::info!(target: "ruvi::lsp", "{} not started: {} is off limits", key.name, key.root.display());
                    self.seen_off_limits.insert(key.clone());
                    self.off_limits.push(key);
                }
                AttachState::Failed => {}
            }
        }
        if !keys.is_empty() || !pending_keys.is_empty() {
            self.versions.insert(path.clone(), version);
        }
        if !keys.is_empty() {
            self.open.insert(path.clone(), keys);
        }
        self.pending.insert(
            path.clone(),
            PendingDoc {
                language: language.to_owned(),
                version,
                text: text.clone(),
                servers: pending_keys,
                questions,
            },
        );
        self.answer_ready(&path);
    }

    fn handle_change(&mut self, path: &Path, version: BufferVersion, update: &DocUpdate) {
        let Some(abs) = absolute(path) else { return };
        self.versions.insert(abs.clone(), version);
        let mut latest_text = None;
        if let Some(pending) = self.pending.get_mut(&abs) {
            pending.version = version;
            match update {
                DocUpdate::Full(text) => pending.text = text.clone(),
                DocUpdate::Incremental(changes) => {
                    latest_text = latest_text_from_changes(changes);
                    if let Some(next) = &latest_text {
                        pending.text = next.clone();
                    }
                }
            }
        }
        self.change(&abs, version, update, latest_text);
    }

    fn handle_save(&mut self, path: &Path, text: &Rope) {
        let Some(abs) = absolute(path) else { return };
        if let Some(pending) = self.pending.get_mut(&abs) {
            pending.text = text.clone();
        }
        let (Some(keys), Some(uri)) = (self.open.get(&abs), path_to_uri(&abs)) else {
            return;
        };
        let (mut with_text, mut without_text) = (None, None);
        for key in keys {
            let Some(client) = self.manager.client(key) else {
                continue;
            };
            let Some(policy) = client.save_policy() else {
                continue;
            };
            let frame = if policy.include_text {
                with_text.get_or_insert_with(|| encode_did_save(&uri, Some(text)))
            } else {
                without_text.get_or_insert_with(|| encode_did_save(&uri, None))
            };
            if let Err(err) = client.connection().notify_raw(Arc::clone(frame)) {
                tracing::debug!(target: "ruvi::lsp", "{}: {err}", key.name);
            }
        }
    }

    fn handle_close(&mut self, path: &Path) {
        self.each(path, LspClient::did_close);
        let key_path = absolute(path).unwrap_or_else(|| path.to_path_buf());
        self.open.remove(&key_path);
        if let Some(doc) = self.pending.remove(&key_path) {
            self.answer(doc.questions, &[]);
        }
        self.versions.remove(&key_path);
        self.published.retain(|(file, _), _| *file != key_path);
    }

    fn change(
        &self,
        path: &Path,
        version: BufferVersion,
        update: &DocUpdate,
        mut latest_text: Option<Rope>,
    ) {
        let (Some(keys), Some(uri)) = (self.open.get(path), path_to_uri(path)) else {
            return;
        };
        let mut full_frame: Option<Arc<[u8]>> = None;
        for key in keys {
            let Some(client) = self.manager.client(key) else {
                continue;
            };
            let result = match (client.change_kind(), update) {
                (TextDocumentSyncKind::NONE, _) => Ok(()),
                (TextDocumentSyncKind::INCREMENTAL, DocUpdate::Incremental(changes)) => {
                    let events = content_changes(changes, client.position_encoding());
                    client.did_change(uri.clone(), version, events)
                }
                (_, DocUpdate::Full(text)) => {
                    let frame = full_frame
                        .get_or_insert_with(|| encode_did_change_full(&uri, version, text));
                    client.did_change_raw(uri.clone(), version, Arc::clone(frame))
                }
                (_, DocUpdate::Incremental(changes)) => {
                    let frame = full_frame.get_or_insert_with(|| {
                        let text = latest_text.get_or_insert_with(|| {
                            latest_text_from_changes(changes).unwrap_or_default()
                        });
                        encode_did_change_full(&uri, version, text)
                    });
                    client.did_change_raw(uri.clone(), version, Arc::clone(frame))
                }
            };
            if let Err(err) = result {
                tracing::debug!(target: "ruvi::lsp", "{}: {err}", key.name);
            }
        }
    }

    /// Runs `f` on every server the document is attached to.
    fn each<F>(&self, path: &Path, f: F)
    where
        F: Fn(&LspClient, lsp_types::Uri) -> Result<(), super::RequestError>,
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

fn spawn_nav(clients: Vec<Arc<LspClient>>, request: NavRequest, notices: &Notifier) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = navigate::run(clients, request).await;
        notices.send(SyncNotice::Nav(reply));
    });
}

fn spawn_completion(clients: Vec<Arc<LspClient>>, request: CompletionRequest, notices: &Notifier) {
    let notices = notices.clone();
    tokio::spawn(async move {
        let reply = complete::run(clients, request).await;
        notices.send(SyncNotice::Completion(reply));
    });
}
