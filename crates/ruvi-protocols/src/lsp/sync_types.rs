//! What the editor sends to the sync thread and what comes back.

use std::path::PathBuf;

use lsp_types::{Range, TextDocumentContentChangeEvent, TextDocumentSyncKind};
use ropey::Rope;
use ruvi_core::buffer::BufferChange;
use ruvi_core::tx::BufferVersion;

use super::PositionEncoding;
use super::complete::{CompletionReply, CompletionRequest};
use super::manager::ServerDefinition;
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
    /// Stops the server with this name (all when `None`), running, starting
    /// or failed. The editor then announces its open files again, which
    /// starts it.
    Restart(Option<String>),
}

/// Builds `didChange` content change events for a server's sync kind.
pub(super) fn build_change_events(
    kind: TextDocumentSyncKind,
    encoding: PositionEncoding,
    update: &DocUpdate,
) -> Option<Vec<TextDocumentContentChangeEvent>> {
    match (kind, update) {
        (TextDocumentSyncKind::NONE, _) => None,
        (TextDocumentSyncKind::INCREMENTAL, DocUpdate::Incremental(changes)) => {
            Some(content_changes(changes, encoding))
        }
        (_, DocUpdate::Full(text)) => Some(vec![full_text(text)]),
        // A server that wants full text: send the text after the last change.
        (_, DocUpdate::Incremental(changes)) => {
            let text = latest_text_from_changes(changes).unwrap_or_default();
            Some(vec![full_text(&text)])
        }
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

/// Computes the document text after the last [`BufferChange`] in `changes`.
pub(super) fn latest_text_from_changes(changes: &[BufferChange]) -> Option<Rope> {
    let last = changes.last()?;
    let mut text = last.pre_image.clone();
    apply_edits(&mut text, last);
    Some(text)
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

pub(super) fn absolute(path: &std::path::Path) -> Option<PathBuf> {
    std::path::absolute(path).ok()
}
