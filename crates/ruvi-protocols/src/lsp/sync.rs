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

use lsp_types::{Range, TextDocumentContentChangeEvent, TextDocumentSyncKind};
use ropey::Rope;
use ruvi_core::buffer::BufferChange;
use ruvi_core::tx::BufferVersion;

use super::connection::Incoming;
use super::encoding::PositionEncoding;
use super::manager::{AttachOutcome, LspManager, ServerDefinition, ServerKey, WorkspaceTrust};
use super::position::byte_to_position;
use super::uri::path_to_uri;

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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncNotice {
    /// A server was not started because its workspace root is not trusted.
    Untrusted {
        /// Server name.
        server: String,
        /// Workspace root the server would run in.
        root: PathBuf,
    },
}

/// Sends [`SyncCommand`]s to the sync thread.
#[derive(Debug)]
pub struct SyncHandle {
    tx: Sender<Msg>,
    notices: Receiver<SyncNotice>,
    thread: Option<JoinHandle<()>>,
}

enum Msg {
    Doc(SyncCommand),
    Shutdown,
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
        let (tx, rx) = mpsc::channel();
        let (notice_tx, notices) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("ruvi-lsp".to_owned())
            .spawn(move || run(&rx, &notice_tx, setup))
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

fn run(rx: &Receiver<Msg>, notices: &Sender<SyncNotice>, setup: Setup) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        tracing::warn!(target: "ruvi::lsp", "cannot start the async runtime");
        return;
    };
    runtime.block_on(async move {
        let (definitions, trust) = setup();
        if definitions.is_empty() {
            return;
        }
        let (manager, mut events) = LspManager::new(definitions, trust);
        // Until the editor shows server messages, drop them; the mailbox
        // keeps only the newest per key either way.
        tokio::spawn(async move {
            while let Some((key, message)) = events.recv().await {
                if let Incoming::Request(req) = &message {
                    tracing::debug!(target: "ruvi::lsp", "{}: unhandled request {}", key.name, req.method);
                }
            }
        });
        let mut docs = Documents::new(manager);
        // `std::sync::mpsc::Receiver::recv` blocks this thread, which is
        // fine: nothing else runs here besides the servers' reader tasks,
        // and they get the runtime while `handle` awaits.
        while let Ok(msg) = rx.recv() {
            match msg {
                Msg::Doc(command) => {
                    docs.handle(command).await;
                    for key in docs.untrusted.drain(..) {
                        let _ = notices.send(SyncNotice::Untrusted {
                            server: key.name,
                            root: key.root,
                        });
                    }
                }
                Msg::Shutdown => break,
            }
        }
        docs.manager.stop_all().await;
    });
}

/// Open documents and the servers each one is attached to.
pub(super) struct Documents {
    manager: LspManager,
    open: HashMap<PathBuf, Vec<ServerKey>>,
    /// Servers refused for an untrusted root since the last drain.
    pub(super) untrusted: Vec<ServerKey>,
}

impl Documents {
    pub(super) fn new(manager: LspManager) -> Self {
        Self {
            manager,
            open: HashMap::new(),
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
            } => self.change(&path, version, &update),
            SyncCommand::Save { path, text } => {
                self.each(&path, |client, uri| client.did_save(uri, &text))
            }
            SyncCommand::Close { path } => {
                self.each(&path, |client, uri| client.did_close(uri));
                self.open.remove(&path);
            }
        }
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
