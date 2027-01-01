//! What the editor sends to the sync thread and what comes back.

use std::path::PathBuf;
use std::sync::Arc;

use lsp_types::{
    DidChangeTextDocumentNotification, DidOpenTextDocumentNotification,
    DidSaveTextDocumentNotification, Notification,
};
use lsp_types::{
    DidChangeTextDocumentParams, DidOpenTextDocumentParams, DidSaveTextDocumentParams, Range,
    TextDocumentContentChangeEvent, TextDocumentContentChangePartial,
    TextDocumentContentChangeWholeDocument, TextDocumentIdentifier, TextDocumentItem, Uri,
    VersionedTextDocumentIdentifier,
};
use ropey::Rope;
use ruvi_core::buffer::BufferChange;
use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::tx::BufferVersion;

use super::PositionEncoding;
use super::client::lsp_version;
use super::complete::{CompletionReply, CompletionRequest};
use super::inlay::InlayReply;
use super::lines::LinesRequest;
use super::manager::ServerDefinition;
use super::name_colors::ColorsReply;
use super::navigate::{NavReply, NavRequest};
use super::position::byte_to_position;
use super::progress::ProgressEvent;
use super::project_symbols::{FindReply, FindRequest};
use super::refactor::{RefactorOutcome, RefactorReply, RefactorRequest};
use super::resolve::{ResolveReply, ResolveRequest};
use super::will_rename::PathRename;
use crate::jsonrpc::encode_notification;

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
    /// Asks for the inlay hints of a file; answered with
    /// [`SyncNotice::InlayHints`].
    InlayHints(LinesRequest),
    /// Asks what the names of a file are; answered with
    /// [`SyncNotice::Colors`].
    Colors(LinesRequest),
    /// Asks for completion at the cursor; answered with
    /// [`SyncNotice::Completion`].
    Completion(CompletionRequest),
    /// Asks for the import of the completion entry being accepted; answered
    /// with [`SyncNotice::Resolved`].
    Resolve(Box<ResolveRequest>),
    /// Searches the project's symbols; answered with [`SyncNotice::Found`].
    Find(FindRequest),
    /// A rename or code action about the cursor; answered with
    /// [`SyncNotice::Refactor`]. The `diagnostics` and `versions` of the
    /// request are filled in by the sync thread.
    Refactor(Box<RefactorRequest>),
    /// Asks what else changes with a rename that is about to happen; answered
    /// with [`SyncNotice::WillRename`].
    WillRename(PathRename),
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

/// Encodes a shared `textDocument/didOpen` notification frame.
pub(super) fn encode_did_open(
    uri: &Uri,
    language: &str,
    version: BufferVersion,
    text: &Rope,
) -> Arc<[u8]> {
    let params = DidOpenTextDocumentParams {
        text_document: TextDocumentItem {
            uri: uri.clone(),
            language_id: language.to_owned().into(),
            version: lsp_version(version),
            text: text.to_string(),
        },
    };
    Arc::from(encode_notification(
        DidOpenTextDocumentNotification::METHOD.as_str(),
        Some(&params),
    ))
}

/// Encodes a shared full-text `textDocument/didChange` notification frame.
pub(super) fn encode_did_change_full(uri: &Uri, version: BufferVersion, text: &Rope) -> Arc<[u8]> {
    let params = DidChangeTextDocumentParams {
        text_document: VersionedTextDocumentIdentifier {
            text_document_identifier: TextDocumentIdentifier { uri: uri.clone() },
            version: lsp_version(version),
        },
        content_changes: vec![
            TextDocumentContentChangeEvent::TextDocumentContentChangeWholeDocument(
                TextDocumentContentChangeWholeDocument::new(text.to_string()),
            ),
        ],
    };
    Arc::from(encode_notification(
        DidChangeTextDocumentNotification::METHOD.as_str(),
        Some(&params),
    ))
}

/// Encodes a shared `textDocument/didSave` notification frame.
pub(super) fn encode_did_save(uri: &Uri, text: Option<&Rope>) -> Arc<[u8]> {
    let params = DidSaveTextDocumentParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        text: text.map(ToString::to_string),
    };
    Arc::from(encode_notification(
        DidSaveTextDocumentNotification::METHOD.as_str(),
        Some(&params),
    ))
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
            events.push(
                TextDocumentContentChangeEvent::TextDocumentContentChangePartial(
                    TextDocumentContentChangePartial::new(
                        Range::new(
                            byte_to_position(&change.pre_image, edit.start.0, encoding),
                            byte_to_position(&change.pre_image, edit.old_end.0, encoding),
                        ),
                        None,
                        edit.replacement.clone(),
                    ),
                ),
            );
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
    /// A server named a library file that the user opened, and may answer
    /// there too if the user lets it.
    Libraries {
        /// Server name.
        server: String,
        /// Folder of the project it runs in.
        root: PathBuf,
        /// The library file.
        file: PathBuf,
    },
    /// No server may run for a file, so nothing was started and there is
    /// nothing to ask.
    OffLimits {
        /// Workspace root a server would run in.
        root: PathBuf,
    },
    /// A server stopped by itself. It stays off until a
    /// [`SyncCommand::Restart`].
    Stopped {
        /// Server name.
        server: String,
    },
    /// A server published diagnostics for an open file.
    Diagnostics(DiagnosticsUpdate),
    /// A server said how a file that is not open is doing.
    ClosedFile(ClosedFileProblems),
    /// The answer to a [`SyncCommand::Nav`].
    Nav(NavReply),
    /// The answer to a [`SyncCommand::InlayHints`].
    InlayHints(InlayReply),
    /// The answer to a [`SyncCommand::Colors`].
    Colors(ColorsReply),
    /// The answer to a [`SyncCommand::Completion`].
    Completion(CompletionReply),
    /// The answer to a [`SyncCommand::Resolve`].
    Resolved(ResolveReply),
    /// The answer to a [`SyncCommand::Find`].
    Found(FindReply),
    /// The answer to a [`SyncCommand::Refactor`].
    Refactor(RefactorReply),
    /// The answer to a [`SyncCommand::WillRename`]: never a list of actions.
    WillRename(PathRename, RefactorOutcome),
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

/// How a file of the project that is not open is doing, by a server that checks
/// them all, such as `rust-analyzer` after a save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedFileProblems {
    /// The file.
    pub path: PathBuf,
    /// Server name.
    pub server: String,
    /// Its worst problem; `None` when it has none any more.
    pub worst: Option<DiagnosticSeverity>,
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

pub(super) fn absolute(path: &std::path::Path) -> Option<PathBuf> {
    std::path::absolute(path).ok()
}
