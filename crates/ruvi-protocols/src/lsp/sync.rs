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

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::mpsc as async_mpsc;

use lsp_types::{
    Diagnostic, PublishDiagnosticsParams, Range, TextDocumentContentChangeEvent,
    TextDocumentSyncKind,
};
use ropey::Rope;
use ruvi_core::buffer::BufferChange;
use ruvi_core::tx::BufferVersion;

use super::connection::Incoming;
use super::encoding::PositionEncoding;
use super::manager::{AttachOutcome, LspManager, ServerDefinition, ServerKey, WorkspaceTrust};
use super::navigate::{self, NavReply, NavRequest};
use super::position::byte_to_position;
use super::progress::{self, ProgressEvent};
use super::refactor::{self, RefactorReply, RefactorRequest};
use super::uri::{path_to_uri, uri_to_path};

/// How long [`SyncHandle::shutdown`] waits for servers to exit.
pub const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

/// What changed in a document since the servers last saw it.
#[derive(Clone, Debug)]
pub enum DocUpdate {
    /// The edits in order; each one applies to the text its `pre_image` holds.
    Incremental(Vec<BufferChange>),
    /// The current text.
    Full(Rope),
}

/// A document event for the servers.
#[derive(Clone, Debug)]
pub enum SyncCommand {
    /// A file was opened (or changed language or path).
    Open {
        /// File path.
        path: PathBuf,
        /// Filetype used as the LSP `languageId`.
        language: String,
        /// Buffer version of `text`.
        version: BufferVersion,
        /// Current text.
        text: Rope,
    },
    /// The text changed; `version` is the buffer version after the update.
    Change {
        /// File path.
        path: PathBuf,
        /// Buffer version after the update.
        version: BufferVersion,
        /// What changed.
        update: DocUpdate,
    },
    /// The file was written.
    Save {
        /// File path.
        path: PathBuf,
        /// Text on disk.
        text: Rope,
    },
    /// The buffer was closed.
    Close {
        /// File path.
        path: PathBuf,
    },
    /// Hover or a "go to" question about the cursor; answered with
    /// [`SyncNotice::Nav`].
    Nav(NavRequest),
    /// A rename or code action about the cursor; answered with
    /// [`SyncNotice::Refactor`]. The `diagnostics` and `versions` of the
    /// request are filled in by the sync thread.
    Refactor(Box<RefactorRequest>),
    /// The installed servers changed (an install, update, removal or
    /// rollback): the new definitions replace the old ones, servers that
    /// differ stop, and [`SyncNotice::Reloaded`] asks the editor to announce
    /// its open files again so they attach to the new servers (or detach).
    Reload(Vec<ServerDefinition>),
}

/// The `didChange` events for `changes`, in the order the server applies them.
///
/// Each [`BufferChange`] holds sorted, non-overlapping edits in the
/// coordinates of its `pre_image`. A server applies events one after the
/// other, so the edits of one change are sent last to first: that keeps the
/// positions of the earlier ones valid.
#[must_use]
pub fn content_changes(
    changes: &[BufferChange],
    encoding: PositionEncoding,
) -> Vec<TextDocumentContentChangeEvent> {
    let mut events = Vec::new();
    for change in changes {
        for edit in change.changes.edits().iter().rev() {
            if edit.is_no_op() {
                continue;
            }
            events.push(TextDocumentContentChangeEvent {
                range: Some(Range::new(
                    byte_to_position(&change.pre_image, edit.start.0, encoding),
                    byte_to_position(&change.pre_image, edit.old_end.0, encoding),
                )),
                range_length: None,
                text: edit.replacement.clone(),
            });
        }
    }
    events
}

/// Something the editor should tell the user about.
#[derive(Clone, Debug, PartialEq)]
pub enum SyncNotice {
    /// A server was not started because its workspace root is not trusted.
    Untrusted {
        /// Server name.
        server: String,
        /// Workspace root the server would run in.
        root: PathBuf,
    },
    /// A server published diagnostics for an open file.
    Diagnostics(DiagnosticsUpdate),
    /// The answer to a [`SyncCommand::Nav`].
    Nav(NavReply),
    /// The answer to a [`SyncCommand::Refactor`].
    Refactor(RefactorReply),
    /// A [`SyncCommand::Reload`] was applied: announce every open file again.
    Reloaded,
    /// A server reported work done progress (`$/progress`).
    Progress(ProgressEvent),
}

/// What a server said about one open file (`textDocument/publishDiagnostics`),
/// not yet converted to byte offsets: the editor still has the text of
/// [`version`](Self::version) in its change history and converts there.
#[derive(Clone, Debug, PartialEq)]
pub struct DiagnosticsUpdate {
    /// The file.
    pub path: PathBuf,
    /// Server name.
    pub server: String,
    /// Buffer version the positions refer to: the one the server named, or
    /// the last one sent to it.
    pub version: BufferVersion,
    /// How the server counts columns.
    pub encoding: PositionEncoding,
    /// The complete new list; empty clears the file.
    pub items: Vec<lsp_types::Diagnostic>,
}

/// Sends [`SyncCommand`]s to the sync thread.
#[derive(Debug)]
pub struct SyncHandle {
    tx: async_mpsc::UnboundedSender<Msg>,
    notices: Receiver<SyncNotice>,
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
        let thread = std::thread::Builder::new()
            .name("ruvi-lsp".to_owned())
            .spawn(move || run(rx, &notifier, setup))
            .ok()?;
        Some(Self {
            tx,
            notices,
            thread: Some(thread),
        })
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

fn run(mut rx: async_mpsc::UnboundedReceiver<Msg>, notices: &Notifier, setup: Setup) {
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
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(Msg::Doc(SyncCommand::Nav(request))) => docs.navigate(request, notices),
                    Some(Msg::Doc(SyncCommand::Refactor(request))) => {
                        docs.refactor(request, notices);
                    }
                    Some(Msg::Doc(SyncCommand::Reload(definitions))) => {
                        docs.manager.set_definitions(definitions).await;
                        notices.send(SyncNotice::Reloaded);
                    }
                    Some(Msg::Doc(command)) => {
                        docs.handle(command).await;
                        for key in docs.untrusted.drain(..) {
                            notices.send(SyncNotice::Untrusted {
                                server: key.name,
                                root: key.root,
                            });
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
}

impl Documents {
    pub(super) fn new(manager: LspManager) -> Self {
        Self {
            manager,
            open: HashMap::new(),
            versions: HashMap::new(),
            published: HashMap::new(),
            untrusted: Vec::new(),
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
            } => {
                if let Some(abs) = absolute(&path) {
                    self.versions.insert(abs, version);
                }
                self.change(&path, version, &update);
            }
            SyncCommand::Save { path, text } => {
                self.each(&path, |client, uri| client.did_save(uri, &text))
            }
            SyncCommand::Close { path } => {
                self.each(&path, |client, uri| client.did_close(uri));
                self.open.remove(&path);
                self.versions.remove(&path);
                self.published.retain(|(file, _), _| *file != path);
            }
            // Handled by `navigate`, which needs the notice channel.
            SyncCommand::Nav(_) | SyncCommand::Refactor(_) | SyncCommand::Reload(_) => {}
        }
    }

    /// Starts answering `request` in the background; the reply goes out as a
    /// [`SyncNotice::Nav`] (also when no server is attached to the file).
    fn navigate(&self, request: NavRequest, notices: &Notifier) {
        let clients = absolute(&request.path)
            .and_then(|path| self.open.get(&path))
            .map(|keys| {
                keys.iter()
                    .filter_map(|key| self.manager.client(key).cloned())
                    .collect()
            })
            .unwrap_or_default();
        let notices = notices.clone();
        tokio::spawn(async move {
            let reply = navigate::run(clients, request).await;
            notices.send(SyncNotice::Nav(reply));
        });
    }

    /// Starts answering a rename or code action request in the background;
    /// the reply goes out as a [`SyncNotice::Refactor`] (also when no server
    /// is attached to the file).
    fn refactor(&self, mut request: Box<RefactorRequest>, notices: &Notifier) {
        let path = absolute(&request.path);
        let clients = path
            .as_ref()
            .and_then(|path| self.open.get(path))
            .map(|keys| {
                keys.iter()
                    .filter_map(|key| self.manager.client(key).cloned())
                    .collect()
            })
            .unwrap_or_default();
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
            self.each(&path, |client, uri| client.did_close(uri));
            self.open.remove(&path);
        }
        let Some(uri) = path_to_uri(&path) else {
            return;
        };
        let mut keys = Vec::new();
        for outcome in self.manager.attach(&path, language).await {
            match outcome {
                AttachOutcome::Attached(key, client) => {
                    if client
                        .did_open(uri.clone(), language, version, text.to_string())
                        .is_ok()
                    {
                        keys.push(key);
                    }
                }
                AttachOutcome::Untrusted(key) => {
                    tracing::info!(target: "ruvi::lsp", "{} not started: {} is not trusted", key.name, key.root.display());
                    self.untrusted.push(key);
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
            let events = match (client.change_kind(), update) {
                (TextDocumentSyncKind::NONE, _) => return Ok(()),
                (TextDocumentSyncKind::INCREMENTAL, DocUpdate::Incremental(changes)) => {
                    content_changes(changes, client.position_encoding())
                }
                (_, DocUpdate::Full(text)) => vec![full_text(text)],
                // A server that wants full text: send the text after the last change.
                (_, DocUpdate::Incremental(changes)) => {
                    let mut text = changes.first().map(|c| c.pre_image.clone());
                    if let Some(text) = text.as_mut() {
                        for change in changes {
                            *text = change.pre_image.clone();
                            apply_edits(text, change);
                        }
                    }
                    vec![full_text(&text.unwrap_or_default())]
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

/// Applies `change` to `text` (which must be its `pre_image`).
fn apply_edits(text: &mut Rope, change: &BufferChange) {
    for edit in change.changes.edits().iter().rev() {
        let start = text.byte_to_char(edit.start.0);
        let end = text.byte_to_char(edit.old_end.0);
        text.remove(start..end);
        text.insert(start, &edit.replacement);
    }
}

fn full_text(text: &Rope) -> TextDocumentContentChangeEvent {
    TextDocumentContentChangeEvent {
        range: None,
        range_length: None,
        text: text.to_string(),
    }
}

fn absolute(path: &Path) -> Option<PathBuf> {
    std::path::absolute(path).ok()
}

#[cfg(test)]
mod tests {
    use ruvi_core::buffer::Buffer;
    use ruvi_core::coords::ByteIdx;
    use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    use super::*;
    use crate::lsp::progress::ProgressKind;

    fn edit(buf: &mut Buffer, edits: Vec<(usize, usize, &str)>) {
        let edits = edits
            .into_iter()
            .map(|(s, e, t)| Edit::new(ByteIdx(s), ByteIdx(e), t))
            .collect();
        let changes = ChangeSet::from_edits(edits, buf.rope()).unwrap();
        buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
            .unwrap();
    }

    /// Applies LSP events the way a server does.
    fn apply(
        mut text: Rope,
        events: &[TextDocumentContentChangeEvent],
        enc: PositionEncoding,
    ) -> String {
        for ev in events {
            let range = ev.range.unwrap();
            let r = super::super::position::range_to_bytes(&text, range, enc);
            let start = text.byte_to_char(r.start);
            let end = text.byte_to_char(r.end);
            text.remove(start..end);
            text.insert(start, &ev.text);
        }
        text.to_string()
    }

    #[test]
    fn events_replay_to_the_current_text_for_every_encoding() {
        for enc in [
            PositionEncoding::Utf8,
            PositionEncoding::Utf16,
            PositionEncoding::Utf32,
        ] {
            let mut buf = Buffer::from_text("héllo 😀 wörld\nsecond line\nthird");
            let v0 = buf.version();
            let start = buf.rope().clone();
            edit(&mut buf, vec![(0, 1, "H"), (15, 20, "WÖRLD!")]);
            edit(&mut buf, vec![(0, 0, "new\n")]);
            edit(&mut buf, vec![(30, 36, "")]);
            let changes: Vec<BufferChange> = buf.changes_since(v0).unwrap().cloned().collect();
            let events = content_changes(&changes, enc);
            assert_eq!(
                apply(start, &events, enc),
                buf.rope().to_string(),
                "{enc:?}"
            );
        }
    }

    /// A language server in Python: answers `initialize` and reports one
    /// warning for every document it opens, then exits on `exit`.
    const FAKE_SERVER: &str = r#"
import json, sys
def read():
    n = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        if line.lower().startswith(b"content-length:"):
            n = int(line.split(b":")[1])
    return json.loads(sys.stdin.buffer.read(n))
def send(m):
    b = json.dumps(m).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(b) + b)
    sys.stdout.buffer.flush()
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    if m.get("method") == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "positionEncoding": "utf-8", "textDocumentSync": {"openClose": True, "change": 2},
            "hoverProvider": True, "definitionProvider": True,
            "renameProvider": True, "codeActionProvider": True}}})
    elif m.get("method") == "textDocument/rename":
        uri = m["params"]["textDocument"]["uri"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"documentChanges": [{
            "textDocument": {"uri": uri, "version": None},
            "edits": [{"range": {"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 5}},
                       "newText": m["params"]["newName"]}]}]}})
    elif m.get("method") == "textDocument/codeAction":
        uri = m["params"]["textDocument"]["uri"]
        n = len(m["params"]["context"]["diagnostics"])
        send({"jsonrpc": "2.0", "id": m["id"], "result": [
            {"title": "fix %d" % n, "kind": "quickfix", "edit": {"changes": {uri: [
                {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
                 "newText": "// "}]}}},
            {"title": "off", "disabled": {"reason": "no"}}]})
    elif m.get("method") == "textDocument/hover":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"contents": {"kind": "markdown",
            "value": "line %d col %d" % (m["params"]["position"]["line"], m["params"]["position"]["character"])}}})
    elif m.get("method") == "textDocument/definition":
        send({"jsonrpc": "2.0", "id": m["id"], "result": [{"uri": m["params"]["textDocument"]["uri"],
            "range": {"start": {"line": 1, "character": 3}, "end": {"line": 1, "character": 4}}}]})
    elif m.get("method") == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
    elif m.get("method") == "textDocument/didOpen":
        d = m["params"]["textDocument"]
        for value in ({"kind": "begin", "title": "cargo clippy", "percentage": 0},
                      {"kind": "report", "message": "1/2", "percentage": 50},
                      {"kind": "end"}):
            send({"jsonrpc": "2.0", "method": "$/progress",
                  "params": {"token": "fake/check", "value": value}})
        send({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {
            "uri": d["uri"], "diagnostics": [{"range": {"start": {"line": 0, "character": 0},
            "end": {"line": 0, "character": 2}}, "severity": 2, "message": "fake warning"}]}})
"#;

    #[test]
    fn server_progress_reaches_the_editor_thread_and_wakes_it() {
        // Regression: `$/progress` used to be dropped by the sync thread, so
        // the editor never showed "cargo clippy" and friends.
        let Ok(python) = which_python() else { return };
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("server.py");
        std::fs::write(&script, FAKE_SERVER).unwrap();
        let root = dir.path().to_path_buf();
        let setup: Setup = Box::new(move || {
            let definition = ServerDefinition {
                name: "fake".into(),
                command: super::super::ServerCommand {
                    program: python,
                    args: vec!["-I".into(), script.display().to_string()],
                },
                languages: vec!["rust".into()],
                root_markers: vec![],
                initialization_options: None,
                settings: None,
            };
            (vec![definition], Arc::new(|_: &Path| true))
        });
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        let wake: Waker = Arc::new(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let handle = SyncHandle::spawn_with_waker(setup, wake).unwrap();
        let buf = Buffer::from_text("fn main() {}\n");
        handle.send(SyncCommand::Open {
            path: root.join("a.rs"),
            language: "rust".into(),
            version: buf.version(),
            text: buf.rope().clone(),
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut phases = Vec::new();
        while !matches!(phases.last(), Some(ProgressKind::End { .. })) {
            match handle.try_notice() {
                Some(SyncNotice::Progress(event)) => {
                    assert_eq!(
                        (event.server.as_str(), event.token.as_str()),
                        ("fake", "fake/check")
                    );
                    phases.push(event.kind);
                }
                _ => {
                    assert!(std::time::Instant::now() < deadline, "no progress in 10 s");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        // The begin (with the title) always arrives; a report may be
        // replaced by a newer one, never the begin or the end.
        assert!(matches!(&phases[0], ProgressKind::Begin { title, .. } if title == "cargo clippy"));
        assert!(wakes.load(std::sync::atomic::Ordering::SeqCst) >= phases.len());
        handle.shutdown();
    }

    #[test]
    fn server_diagnostics_reach_the_editor_thread() {
        let Ok(python) = which_python() else { return };
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("server.py");
        std::fs::write(&script, FAKE_SERVER).unwrap();
        let root = dir.path().to_path_buf();
        let setup: Setup = Box::new(move || {
            let definition = ServerDefinition {
                name: "fake".into(),
                command: super::super::ServerCommand {
                    program: python,
                    args: vec!["-I".into(), script.display().to_string()],
                },
                languages: vec!["rust".into()],
                root_markers: vec![],
                initialization_options: None,
                settings: None,
            };
            (vec![definition], Arc::new(|_: &Path| true))
        });
        let handle = SyncHandle::spawn(setup).unwrap();
        let file = root.join("a.rs");
        let buf = Buffer::from_text("fn main() {}\n");
        handle.send(SyncCommand::Open {
            path: file.clone(),
            language: "rust".into(),
            version: buf.version(),
            text: buf.rope().clone(),
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let update = loop {
            match handle.try_notice() {
                Some(SyncNotice::Diagnostics(update)) => break update,
                _ => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "no diagnostics in 10 s"
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        };
        assert_eq!(update.server, "fake");
        assert_eq!(update.path, std::path::absolute(&file).unwrap());
        assert_eq!(update.version, buf.version());
        assert_eq!(update.items[0].message, "fake warning");

        // Hover and go-to-definition on the second line, column 2.
        let text = Rope::from_str("fn main() {}\nlet x = 1;\n");
        let ask = |id, kind| {
            handle.send(SyncCommand::Nav(NavRequest {
                id,
                kind,
                path: file.clone(),
                version: buf.version(),
                text: text.clone(),
                byte: 13 + 2,
            }));
            loop {
                match handle.try_notice() {
                    Some(SyncNotice::Nav(reply)) => break reply,
                    _ => {
                        assert!(std::time::Instant::now() < deadline, "no reply in 10 s");
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        };
        let hover = ask(1, navigate::NavKind::Hover);
        assert_eq!(hover.id, 1);
        assert_eq!(
            hover.outcome,
            navigate::NavOutcome::Hover("line 1 col 2".into())
        );
        let def = ask(2, navigate::NavKind::Definition);
        let navigate::NavOutcome::Locations(found) = def.outcome else {
            panic!("{:?}", def.outcome);
        };
        assert_eq!((found[0].row, found[0].col), (1, 3));
        assert_eq!(found[0].preview, "let x = 1;");
        assert_eq!(
            ask(3, navigate::NavKind::References).outcome,
            navigate::NavOutcome::Unsupported,
            "the fake server has no referencesProvider"
        );
        handle.shutdown();
    }

    #[test]
    fn a_server_installed_later_attaches_after_a_reload() {
        let Ok(python) = which_python() else { return };
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("server.py");
        std::fs::write(&script, FAKE_SERVER).unwrap();
        let definition = ServerDefinition {
            name: "fake".into(),
            command: super::super::ServerCommand {
                program: python,
                args: vec!["-I".into(), script.display().to_string()],
            },
            languages: vec!["rust".into()],
            root_markers: vec![],
            initialization_options: None,
            settings: None,
        };
        let setup: Setup = Box::new(|| (Vec::new(), Arc::new(|_: &Path| true)));
        let handle = SyncHandle::spawn(setup).unwrap();
        let file = dir.path().join("a.rs");
        let buf = Buffer::from_text("fn main() {}\n");
        let open = || SyncCommand::Open {
            path: file.clone(),
            language: "rust".into(),
            version: buf.version(),
            text: buf.rope().clone(),
        };
        let wait = |want: fn(&SyncNotice) -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            loop {
                match handle.try_notice() {
                    Some(n) if want(&n) => return n,
                    _ => {
                        assert!(std::time::Instant::now() < deadline, "no notice in 10 s");
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
        };

        // No server yet: nothing attaches.
        handle.send(open());
        handle.send(SyncCommand::Reload(vec![definition]));
        wait(|n| matches!(n, SyncNotice::Reloaded));
        // The editor announces the file again; now the server answers.
        handle.send(open());
        let SyncNotice::Diagnostics(update) = wait(|n| matches!(n, SyncNotice::Diagnostics(_)))
        else {
            unreachable!()
        };
        assert_eq!(update.server, "fake");

        // The server is removed: the reload stops it.
        handle.send(SyncCommand::Reload(Vec::new()));
        wait(|n| matches!(n, SyncNotice::Reloaded));
        handle.send(SyncCommand::Nav(NavRequest {
            id: 9,
            kind: navigate::NavKind::Hover,
            path: file.clone(),
            version: buf.version(),
            text: buf.rope().clone(),
            byte: 0,
        }));
        let SyncNotice::Nav(reply) = wait(|n| matches!(n, SyncNotice::Nav(_))) else {
            unreachable!()
        };
        assert_eq!(reply.outcome, navigate::NavOutcome::Unsupported);
        handle.shutdown();
    }

    #[test]
    fn without_servers_a_question_is_answered_unsupported() {
        let setup: Setup = Box::new(|| (Vec::new(), Arc::new(|_: &Path| true)));
        let handle = SyncHandle::spawn(setup).unwrap();
        handle.send(SyncCommand::Nav(NavRequest {
            id: 7,
            kind: navigate::NavKind::Hover,
            path: PathBuf::from("/w/a.rs"),
            version: BufferVersion(1),
            text: Rope::new(),
            byte: 0,
        }));
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(SyncNotice::Nav(reply)) = handle.try_notice() {
                assert_eq!(reply.outcome, navigate::NavOutcome::Unsupported);
                break;
            }
            assert!(std::time::Instant::now() < deadline, "no reply");
            std::thread::sleep(Duration::from_millis(10));
        }
        handle.shutdown();
    }

    #[test]
    fn rename_and_code_actions_round_trip() {
        use super::super::refactor::{RefactorOp, RefactorOutcome};
        let Ok(python) = which_python() else { return };
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("server.py");
        std::fs::write(&script, FAKE_SERVER).unwrap();
        let root = dir.path().to_path_buf();
        let setup: Setup = Box::new(move || {
            let definition = ServerDefinition {
                name: "fake".into(),
                command: super::super::ServerCommand {
                    program: python,
                    args: vec!["-I".into(), script.display().to_string()],
                },
                languages: vec!["rust".into()],
                root_markers: vec![],
                initialization_options: None,
                settings: None,
            };
            (vec![definition], Arc::new(|_: &Path| true))
        });
        let handle = SyncHandle::spawn(setup).unwrap();
        let file = root.join("a.rs");
        let buf = Buffer::from_text("fn main() {}\nlet x = 1;\n");
        handle.send(SyncCommand::Open {
            path: file.clone(),
            language: "rust".into(),
            version: buf.version(),
            text: buf.rope().clone(),
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let wait = |want: fn(&SyncNotice) -> bool| loop {
            match handle.try_notice() {
                Some(n) if want(&n) => break n,
                _ => {
                    assert!(std::time::Instant::now() < deadline, "no notice in 10 s");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        };
        // The server's warning on line 0 is known before the questions.
        wait(|n| matches!(n, SyncNotice::Diagnostics(_)));
        let ask = |id, byte, op| {
            handle.send(SyncCommand::Refactor(Box::new(RefactorRequest {
                id,
                path: file.clone(),
                version: buf.version(),
                text: buf.rope().clone(),
                byte,
                op,
                diagnostics: Vec::new(),
                versions: HashMap::new(),
            })));
            let SyncNotice::Refactor(reply) = wait(|n| matches!(n, SyncNotice::Refactor(_))) else {
                unreachable!()
            };
            assert_eq!(reply.id, id);
            reply.outcome
        };

        let RefactorOutcome::Edit(plan) = ask(1, 17, RefactorOp::Rename("y".into())) else {
            panic!("rename gave no edit");
        };
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].edits[0].new_text, "y");
        assert_eq!(
            plan.versions.get(&std::path::absolute(&file).unwrap()),
            Some(&buf.version()),
            "the plan names the version the server saw"
        );

        // On the warning the context holds it; elsewhere it does not. The
        // disabled action is left out.
        let titles = |outcome: RefactorOutcome| match outcome {
            RefactorOutcome::Actions(items) => {
                items.into_iter().map(|i| i.title).collect::<Vec<_>>()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(
            titles(ask(2, 0, RefactorOp::ListActions { end: 0 })),
            ["fix 1"]
        );
        assert_eq!(
            titles(ask(3, 20, RefactorOp::ListActions { end: 20 })),
            ["fix 0"]
        );
        let RefactorOutcome::Actions(items) = ask(4, 0, RefactorOp::ListActions { end: 0 }) else {
            panic!()
        };
        let RefactorOutcome::Edit(plan) =
            ask(5, 0, RefactorOp::RunAction(Box::new(items[0].clone())))
        else {
            panic!("the action gave no edit");
        };
        assert_eq!(plan.files[0].edits[0].new_text, "// ");
        handle.shutdown();
    }
    fn which_python() -> Result<PathBuf, ()> {
        ["/usr/bin/python3", "/usr/local/bin/python3", "/bin/python3"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.exists())
            .ok_or(())
    }

    #[test]
    fn no_op_edits_send_nothing() {
        let mut buf = Buffer::from_text("abc");
        let v0 = buf.version();
        edit(&mut buf, vec![(1, 1, "x")]);
        let changes: Vec<BufferChange> = buf.changes_since(v0).unwrap().cloned().collect();
        assert_eq!(content_changes(&changes, PositionEncoding::Utf8).len(), 1);
        assert!(content_changes(&[], PositionEncoding::Utf8).is_empty());
    }
}
