//! Whole-document formatting (`<leader>f` and format on save) as a
//! [`RefactorOp::Format`](super::refactor::RefactorOp::Format).
//!
//! The edits the server answers with are returned as an
//! [`EditPlan`], so the editor applies them like
//! any other refactor: against the version the server saw, all or nothing,
//! as one undo step.

use std::path::Path;
use std::time::Duration;

use super::client::LspClient;
use super::edits::{FormatError, format_document, formatting_options};
use super::fanout::Step;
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

/// Whether `client` advertises whole-document formatting.
pub(super) fn supports(client: &LspClient) -> bool {
    match &client.capabilities().document_formatting_provider {
        Some(lsp_types::OneOf::Left(enabled)) => *enabled,
        Some(lsp_types::OneOf::Right(_)) => true,
        None => false,
    }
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
    run_one_step(client, uri, path, request, settings)
        .await
        .map(|step| match step {
            Step::Ready(out) | Step::Fallback(out) | Step::Abort(out) => out,
        })
}

/// Like [`run_one`], distinguishing usable edits, fallbacks, and stale aborts.
pub(super) async fn run_one_step(
    client: &LspClient,
    uri: &lsp_types::Uri,
    path: &Path,
    request: &RefactorRequest,
    settings: FormatSettings,
) -> Option<Step<RefactorOutcome, RefactorOutcome>> {
    let options = formatting_options(settings.tab_size, settings.insert_spaces);
    let edits = format_document(client, uri, request.version, options, settings.timeout).await;
    Some(match edits {
        Err(FormatError::Unsupported) => return None,
        Err(FormatError::TimedOut) => Step::Fallback(RefactorOutcome::Failed(format!(
            "{} timed out",
            client.name()
        ))),
        Err(FormatError::Request(RequestError::Stale)) => Step::Abort(RefactorOutcome::Nothing),
        Err(FormatError::Request(err)) => {
            Step::Fallback(RefactorOutcome::Failed(format!("{}: {err}", client.name())))
        }
        Ok(edits) if edits.is_empty() => Step::Fallback(RefactorOutcome::Nothing),
        Ok(edits) => Step::Ready(RefactorOutcome::Edit(EditPlan {
            files: vec![FileEdits {
                path: path.to_path_buf(),
                edits,
            }],
            encoding: client.position_encoding(),
            versions: [(path.to_path_buf(), request.version)].into(),
        })),
    })
}

#[cfg(test)]
#[path = "format_tests.rs"]
mod tests;
