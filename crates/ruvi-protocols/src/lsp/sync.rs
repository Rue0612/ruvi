//! Keeps language servers' copies of open files in step with the editor
//! (`didOpen`, `didChange`, `didSave`, `didClose`).
//!
//! The editor thread never waits on a server: it sends [`SyncCommand`]s to a
//! background thread ([`SyncHandle`]) that owns the [`LspManager`] and a small
//! tokio runtime. The runtime and the thread start on the first command, so
//! an editor session without language servers pays for neither.
//!
//! A change arrives as a [`DocUpdate`]: the recorded edits since the last
//! version the servers saw ([`DocUpdate::Incremental`], converted here with
//! each server's own position encoding), or the whole text
//! ([`DocUpdate::Full`]) when the buffer's history no longer reaches back
//! that far, or when a server only accepts full syncs.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::mpsc as async_mpsc;

use lsp_types::{Diagnostic, PublishDiagnosticsParams};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::complete::{self, CompletionRequest};
use super::connection::Incoming;
use super::manager::{AttachOutcome, LspManager, ServerDefinition, ServerKey, WorkspaceTrust};
use super::navigate::{self, NavRequest};
use super::progress;
use super::refactor::{self, RefactorRequest};
use super::uri::{path_to_uri, uri_to_path};

/// How long [`SyncHandle::shutdown`] waits for servers to exit.
pub const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

pub use super::sync_types::{
    DiagnosticsUpdate, DocUpdate, LspStatus, SyncCommand, SyncNotice, content_changes,
};
use super::sync_types::{build_change_events, restart_servers};

/// Sends [`SyncCommand`]s to the sync thread.
#[derive(Debug)]
pub struct SyncHandle {
    tx: async_mpsc::UnboundedSender<Msg>,
    notices: Receiver<SyncNotice>,
    status: Arc<Mutex<LspStatus>>,
    thread: Option<JoinHandle<()>>,
}

/// Queues [`SyncCommand`]s from any thread (see [`SyncHandle::sender`]).
#[derive(Clone, Debug)]
pub struct SyncSender(async_mpsc::UnboundedSender<Msg>);

impl SyncSender {
    /// Queues `command`. Never blocks.
    pub fn send(&self, command: SyncCommand) {
        let _ = self.0.send(Msg::Doc(command));
    }
}

#[derive(Debug)]
enum Msg {
    Doc(SyncCommand),
    Shutdown,
}

/// Called after each [`SyncNotice`] is queued, so an editor that sleeps
/// until its next event wakes up to read it. Must not block.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Queues notices for the editor and wakes it.
#[derive(Clone)]
struct Notifier {
    tx: Sender<SyncNotice>,
    wake: Waker,
}

impl Notifier {
    fn send(&self, notice: SyncNotice) {
        if self.tx.send(notice).is_ok() {
            (self.wake)();
        }
    }
}

/// Builds what the sync thread needs; runs on that thread, so reading
/// catalogs and probing for server programs never delays the editor.
pub type Setup = Box<dyn FnOnce() -> (Vec<ServerDefinition>, Arc<dyn WorkspaceTrust>) + Send>;

impl SyncHandle {
    /// Starts the sync thread. It builds its server list with `setup`
    /// before it handles the first command.
    ///
    /// Returns `None` when the thread cannot be created.
    #[must_use]
    pub fn spawn(setup: Setup) -> Option<Self> {
        Self::spawn_with_waker(setup, Arc::new(|| {}))
    }

    /// Like [`spawn`](Self::spawn), calling `wake` after every notice.
    #[must_use]
    pub fn spawn_with_waker(setup: Setup, wake: Waker) -> Option<Self> {
        let (tx, rx) = async_mpsc::unbounded_channel();
        let (notice_tx, notices) = mpsc::channel();
        let notifier = Notifier {
            tx: notice_tx,
            wake,
        };
        let status: Arc<Mutex<LspStatus>> = Arc::default();
        let thread_status = Arc::clone(&status);
        let thread = std::thread::Builder::new()
            .name("ruvi-lsp".to_owned())
            .spawn(move || run(rx, &notifier, &thread_status, setup))
            .ok()?;
        Some(Self {
            tx,
            notices,
            status,
            thread: Some(thread),
        })
    }

    /// Snapshot of running, failed, untrusted, off-limits, and configured
    /// servers. Never blocks on server I/O.
    #[must_use]
    pub fn status(&self) -> LspStatus {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The next notice for the user, if one is waiting. Never blocks.
    #[must_use]
    pub fn try_notice(&self) -> Option<SyncNotice> {
        self.notices.try_recv().ok()
    }

    /// Queues `command`. Never blocks.
    pub fn send(&self, command: SyncCommand) {
        let _ = self.tx.send(Msg::Doc(command));
    }

    /// A handle that can queue commands from another thread.
    #[must_use]
    pub fn sender(&self) -> SyncSender {
        SyncSender(self.tx.clone())
    }

    /// Stops the servers and the thread, waiting at most [`SHUTDOWN_WAIT`]
    /// (the servers are killed when the process exits).
    pub fn shutdown(mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        let Some(thread) = self.thread.take() else {
            return;
        };
        let deadline = std::time::Instant::now() + SHUTDOWN_WAIT;
        while !thread.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        if thread.is_finished() {
            let _ = thread.join();
        }
    }
}

fn run(
    mut rx: async_mpsc::UnboundedReceiver<Msg>,
    notices: &Notifier,
    status: &Mutex<LspStatus>,
    setup: Setup,
) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        tracing::warn!(target: "ruvi::lsp", "cannot start the async runtime");
        return;
    };
    runtime.block_on(async move {
        let (definitions, trust) = setup();
        let (manager, mut events) = LspManager::new(definitions, trust);
        let mut docs = Documents::new(manager);
        docs.publish_status(status);
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(Msg::Doc(SyncCommand::Nav(request))) => docs.navigate(request, notices),
                    Some(Msg::Doc(SyncCommand::Completion(request))) => {
                        docs.complete(request, notices);
                    }
                    Some(Msg::Doc(SyncCommand::Refactor(request))) => {
                        docs.refactor(request, notices);
                    }
                    Some(Msg::Doc(SyncCommand::Reload(definitions))) => {
                        docs.manager.set_definitions(definitions).await;
                        docs.publish_status(status);
                        notices.send(SyncNotice::Reloaded);
                    }
                    Some(Msg::Doc(SyncCommand::Restart(server))) => {
                        docs.restart(server.as_deref()).await;
                        docs.publish_status(status);
                    }
                    Some(Msg::Doc(command)) => {
                        docs.handle(command).await;
                        docs.publish_status(status);
                        for key in docs.untrusted.drain(..) {
                            notices.send(SyncNotice::Untrusted {
                                server: key.name,
                                root: key.root,
                            });
                        }
                        for key in docs.off_limits.drain(..) {
                            notices.send(SyncNotice::OffLimits { root: key.root });
                        }
                    }
                    Some(Msg::Shutdown) | None => break,
                },
                Some((key, message)) = events.recv() => match &message {
                    Incoming::Notification(note)
                        if note.method == "textDocument/publishDiagnostics" =>
                    {
                        if let Some(update) = docs.diagnostics(&key, note.params.clone()) {
                            notices.send(SyncNotice::Diagnostics(update));
                        }
                    }
                    Incoming::Notification(note) if note.method == "$/progress" => {
                        if let Some(event) = progress::parse(&key.name, note.params.clone()) {
                            notices.send(SyncNotice::Progress(event));
                        }
                    }
                    Incoming::Request(req) => {
                        tracing::debug!(target: "ruvi::lsp", "{}: unhandled request {}", key.name, req.method);
                    }
                    Incoming::Notification(_) => {}
                },
            }
        }
        docs.manager.stop_all().await;
    });
}

/// Open documents and the servers each one is attached to.
pub(super) struct Documents {
    manager: LspManager,
    open: HashMap<PathBuf, Vec<ServerKey>>,
    /// The buffer version the servers last heard for each open file.
    versions: HashMap<PathBuf, BufferVersion>,
    /// The newest diagnostics each server published per open file, kept to
    /// tell code action requests which problems the cursor is on.
    published: HashMap<(PathBuf, String), Vec<Diagnostic>>,
    /// Servers refused for an untrusted root since the last drain.
    pub(super) untrusted: Vec<ServerKey>,
    /// Servers refused for off-limits files since the last drain.
    pub(super) off_limits: Vec<ServerKey>,
    /// Distinct untrusted servers observed for status reporting.
    seen_untrusted: BTreeSet<ServerKey>,
    /// Distinct off-limits servers observed for status reporting.
    seen_off_limits: BTreeSet<ServerKey>,
}

impl Documents {
    pub(super) fn new(manager: LspManager) -> Self {
        Self {
            manager,
            open: HashMap::new(),
            versions: HashMap::new(),
            published: HashMap::new(),
            untrusted: Vec::new(),
            off_limits: Vec::new(),
            seen_untrusted: BTreeSet::new(),
            seen_off_limits: BTreeSet::new(),
        }
    }

    fn publish_status(&self, target: &Mutex<LspStatus>) {
        let snapshot = LspStatus::snapshot(
            &self.manager,
            &self.open,
            &self.seen_untrusted,
            &self.seen_off_limits,
        );
        *target.lock().unwrap_or_else(PoisonError::into_inner) = snapshot;
    }

    async fn restart(&mut self, server: Option<&str>) {
        restart_servers(
            &mut self.manager,
            &mut self.open,
            &mut self.published,
            server,
        )
        .await;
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
            } => {
                if let Some(abs) = absolute(&path) {
                    self.versions.insert(abs, version);
                }
                self.change(&path, version, &update);
            }
            SyncCommand::Save { path, text } => {
                self.each(&path, |client, uri| client.did_save(uri, &text));
            }
            SyncCommand::Close { path } => {
                self.each(&path, super::client::LspClient::did_close);
                self.open.remove(&path);
                self.versions.remove(&path);
                self.published.retain(|(file, _), _| *file != path);
            }
            // Handled in `run`, which needs the notice channel or status lock.
            SyncCommand::Nav(_)
            | SyncCommand::Completion(_)
            | SyncCommand::Refactor(_)
            | SyncCommand::Reload(_)
            | SyncCommand::Restart(_) => {}
        }
    }

    fn clients_for(&self, path: Option<&PathBuf>) -> Vec<Arc<super::LspClient>> {
        path.and_then(|path| self.open.get(path))
            .map(|keys| {
                keys.iter()
                    .filter_map(|key| self.manager.client(key).cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Starts answering `request` in the background; the reply goes out as a
    /// [`SyncNotice::Nav`] (also when no server is attached to the file).
    fn navigate(&self, request: NavRequest, notices: &Notifier) {
        let clients = self.clients_for(absolute(&request.path).as_ref());
        let notices = notices.clone();
        tokio::spawn(async move {
            let reply = navigate::run(clients, request).await;
            notices.send(SyncNotice::Nav(reply));
        });
    }

    /// Starts answering a completion request in the background; the reply
    /// goes out as a [`SyncNotice::Completion`] (also when no server is
    /// attached to the file).
    fn complete(&self, request: CompletionRequest, notices: &Notifier) {
        let clients = self.clients_for(absolute(&request.path).as_ref());
        let notices = notices.clone();
        tokio::spawn(async move {
            let reply = complete::run(clients, request).await;
            notices.send(SyncNotice::Completion(reply));
        });
    }

    /// Starts answering a rename or code action request in the background;
    /// the reply goes out as a [`SyncNotice::Refactor`] (also when no server
    /// is attached to the file).
    fn refactor(&self, mut request: Box<RefactorRequest>, notices: &Notifier) {
        let path = absolute(&request.path);
        let clients = self.clients_for(path.as_ref());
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
        let Some(uri) = path_to_uri(&path) else {
            return;
        };
        let mut keys = Vec::new();
        for outcome in self.manager.attach(&path, language).await {
            match outcome {
                AttachOutcome::Attached(key, client) => {
                    self.seen_untrusted.remove(&key);
                    if client
                        .did_open(uri.clone(), language, version, text.to_string())
                        .is_ok()
                    {
                        keys.push(key);
                    }
                }
                AttachOutcome::Untrusted(key) => {
                    tracing::info!(target: "ruvi::lsp", "{} not started: {} is not trusted", key.name, key.root.display());
                    self.seen_untrusted.insert(key.clone());
                    self.untrusted.push(key);
                }
                AttachOutcome::OffLimits(key) => {
                    tracing::info!(target: "ruvi::lsp", "{} not started: {} is off limits", key.name, key.root.display());
                    self.seen_off_limits.insert(key.clone());
                    self.off_limits.push(key);
                }
                AttachOutcome::Failed(..) => {}
            }
        }
        if !keys.is_empty() {
            self.versions.insert(path.clone(), version);
            self.open.insert(path, keys);
        }
    }

    fn change(&self, path: &Path, version: BufferVersion, update: &DocUpdate) {
        let Some(path) = absolute(path) else { return };
        self.each(&path, |client, uri| {
            let Some(events) =
                build_change_events(client.change_kind(), client.position_encoding(), update)
            else {
                return Ok(());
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

fn absolute(path: &Path) -> Option<PathBuf> {
    std::path::absolute(path).ok()
}

#[cfg(test)]
#[path = "sync_lifecycle_tests.rs"]
mod lifecycle_tests;

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
