//! Whole-document formatting (`<leader>f` and format on save) as a
//! [`RefactorOp::Format`](super::refactor::RefactorOp::Format).
//!
//! The edits the server answers with are returned as an
//! [`EditPlan`](super::refactor::EditPlan), so the editor applies them like
//! any other refactor: against the version the server saw, all or nothing,
//! as one undo step.

use std::path::Path;
use std::time::Duration;

use super::client::LspClient;
use super::edits::{FormatError, format_document, formatting_options};
use super::refactor::{EditPlan, FileEdits, RefactorOutcome, RefactorRequest};
use super::{RequestError, lsp_types};

/// How the buffer wants to be formatted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatSettings {
    /// Width of a tab, in columns.
    pub tab_size: u32,
    /// Whether indentation is spaces rather than tabs.
    pub insert_spaces: bool,
    /// How long one server may take before the request is dropped.
    pub timeout: Duration,
}

/// Asks one server to format the file. `None` when the server cannot format
/// documents, so the caller tries the next server.
pub async fn run_one(
    client: &LspClient,
    uri: &lsp_types::Uri,
    path: &Path,
    request: &RefactorRequest,
    settings: FormatSettings,
) -> Option<RefactorOutcome> {
    let options = formatting_options(settings.tab_size, settings.insert_spaces);
    let edits = format_document(client, uri, request.version, options, settings.timeout).await;
    Some(match edits {
        Err(FormatError::Unsupported) => return None,
        Err(FormatError::TimedOut) => {
            RefactorOutcome::Failed(format!("{} timed out", client.name()))
        }
        Err(FormatError::Request(RequestError::Stale)) => RefactorOutcome::Nothing,
        Err(FormatError::Request(err)) => {
            RefactorOutcome::Failed(format!("{}: {err}", client.name()))
        }
        Ok(edits) if edits.is_empty() => RefactorOutcome::Nothing,
        Ok(edits) => RefactorOutcome::Edit(EditPlan {
            files: vec![FileEdits {
                path: path.to_path_buf(),
                edits,
            }],
            encoding: client.position_encoding(),
            versions: [(path.to_path_buf(), request.version)].into(),
        }),
    })
}

#[cfg(test)]
#[path = "format_tests.rs"]
mod tests;
