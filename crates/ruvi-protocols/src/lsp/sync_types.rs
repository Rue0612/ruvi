//! What the editor sends to the sync thread and what comes back.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use lsp_types::{Range, TextDocumentContentChangeEvent};
use ropey::Rope;
use ruvi_core::buffer::BufferChange;
use ruvi_core::tx::BufferVersion;

use super::PositionEncoding;
use super::complete::{CompletionReply, CompletionRequest};
use super::manager::{LspManager, ServerDefinition, ServerKey};
use super::navigate::{NavReply, NavRequest};
use super::position::byte_to_position;
use super::progress::ProgressEvent;
use super::refactor::{RefactorReply, RefactorRequest};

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
    /// Asks for completion at the cursor; answered with
    /// [`SyncNotice::Completion`].
    Completion(CompletionRequest),
    /// A rename or code action about the cursor; answered with
    /// [`SyncNotice::Refactor`]. The `diagnostics` and `versions` of the
    /// request are filled in by the sync thread.
    Refactor(Box<RefactorRequest>),
    /// The installed servers changed (an install, update, removal or
    /// rollback): the new definitions replace the old ones, servers that
    /// differ stop, and [`SyncNotice::Reloaded`] asks the editor to announce
    /// its open files again so they attach to the new servers (or detach).
    Reload(Vec<ServerDefinition>),
    /// Stops running language servers (all when `None`, or those matching the
    /// server name) and clears their failed-start records so open buffers can
    /// re-attach.
    Restart(Option<String>),
}

/// Snapshot of language server state for `:LspInfo`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LspStatus {
    /// Configured servers and the languages each handles.
    pub configured: Vec<(String, Vec<String>)>,
    /// Running `(server, root)` instances and attached open-buffer counts.
    pub running: Vec<(ServerKey, usize)>,
    /// Servers that failed to start, with the last error message.
    pub failed: Vec<(ServerKey, String)>,
    /// Servers blocked because their workspace root is not trusted.
    pub untrusted: Vec<ServerKey>,
    /// Servers blocked because their workspace root is off-limits.
    pub off_limits: Vec<ServerKey>,
}

impl LspStatus {
    /// Builds a sorted snapshot from the current manager and document state.
    pub(super) fn snapshot(
        manager: &LspManager,
        open: &HashMap<PathBuf, Vec<ServerKey>>,
        untrusted: &BTreeSet<ServerKey>,
        off_limits: &BTreeSet<ServerKey>,
    ) -> Self {
        let mut configured: Vec<(String, Vec<String>)> = manager
            .definitions()
            .iter()
            .map(|d| (d.name.clone(), d.languages.clone()))
            .collect();
        configured.sort_by(|a, b| a.0.cmp(&b.0));

        let mut counts: BTreeMap<ServerKey, usize> = BTreeMap::new();
        for (key, _) in manager.clients() {
            counts.entry(key.clone()).or_insert(0);
        }
        for keys in open.values() {
            for key in keys {
                if let Some(n) = counts.get_mut(key) {
                    *n += 1;
                }
            }
        }
        let running = counts.into_iter().collect();

        let mut failed: Vec<(ServerKey, String)> = manager
            .failed()
            .map(|(k, e)| (k.clone(), e.to_owned()))
            .collect();
        failed.sort_by(|a, b| a.0.cmp(&b.0));

        Self {
            configured,
            running,
            failed,
            untrusted: untrusted.iter().cloned().collect(),
            off_limits: off_limits.iter().cloned().collect(),
        }
    }
}

/// Stops matching running servers, removes them from `open`/`published`, and
/// clears matching failed-start records.
pub(super) async fn restart_servers(
    manager: &mut LspManager,
    open: &mut HashMap<PathBuf, Vec<ServerKey>>,
    published: &mut HashMap<(PathBuf, String), Vec<lsp_types::Diagnostic>>,
    server: Option<&str>,
) {
    let running: Vec<ServerKey> = manager
        .clients()
        .map(|(k, _)| k.clone())
        .filter(|k| server.is_none_or(|name| k.name == name))
        .collect();
    for key in &running {
        manager.stop(key).await;
    }
    open.retain(|_, keys| {
        keys.retain(|k| !running.contains(k));
        !keys.is_empty()
    });
    published.retain(|(_, name), _| server.is_some_and(|s| s != name));
    let failed: Vec<ServerKey> = manager
        .failed()
        .map(|(k, _)| k.clone())
        .filter(|k| server.is_none_or(|name| k.name == name))
        .collect();
    for key in &failed {
        manager.forget_failure(key);
    }
}

/// Builds `didChange` content change events for a server's sync kind.
pub(super) fn build_change_events(
    kind: lsp_types::TextDocumentSyncKind,
    encoding: PositionEncoding,
    update: &DocUpdate,
) -> Option<Vec<TextDocumentContentChangeEvent>> {
    match (kind, update) {
        (lsp_types::TextDocumentSyncKind::NONE, _) => None,
        (lsp_types::TextDocumentSyncKind::INCREMENTAL, DocUpdate::Incremental(changes)) => {
            Some(content_changes(changes, encoding))
        }
        (_, DocUpdate::Full(text)) => Some(vec![full_text(text)]),
        // A server that wants full text: send the text after the last change.
        (_, DocUpdate::Incremental(changes)) => {
            let mut text = changes.first().map(|c| c.pre_image.clone());
            if let Some(text) = text.as_mut() {
                for change in changes {
                    *text = change.pre_image.clone();
                    apply_edits(text, change);
                }
            }
            Some(vec![full_text(&text.unwrap_or_default())])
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

/// Full-document `didChange` payload for servers without incremental sync.
fn full_text(text: &Rope) -> TextDocumentContentChangeEvent {
    TextDocumentContentChangeEvent {
        range: None,
        range_length: None,
        text: text.to_string(),
    }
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
    /// No server may run for a file, so nothing was started and there is
    /// nothing to ask.
    OffLimits {
        /// Workspace root a server would run in.
        root: PathBuf,
    },
    /// A server published diagnostics for an open file.
    Diagnostics(DiagnosticsUpdate),
    /// The answer to a [`SyncCommand::Nav`].
    Nav(NavReply),
    /// The answer to a [`SyncCommand::Completion`].
    Completion(CompletionReply),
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
