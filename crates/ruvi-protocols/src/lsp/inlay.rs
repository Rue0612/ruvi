//! `textDocument/inlayHint` for a whole file: the types and parameter names
//! the editor draws inside lines.

use std::path::PathBuf;
use std::sync::Arc;

use lsp_types::{
    InlayHint, InlayHintParams, InlayHintProvider, Label, Position, Range, TextDocumentIdentifier,
    WorkDoneProgressParams,
};
use lsp_types::{InlayHintRequest, Request};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::client::LspClient;
use super::fanout::{self, Step};
use super::navigate::REQUEST_TIMEOUT;
use super::position::{byte_to_position, position_to_byte};
use super::uri::path_to_uri;
use super::{PositionEncoding, RequestError};

/// Longest hint shown, in characters; a longer one ends in `…`.
pub const MAX_HINT_CHARS: usize = 40;

/// Asks for the hints of an open file.
#[derive(Clone, Debug)]
pub struct InlayRequest {
    /// The open file.
    pub path: PathBuf,
    /// Buffer version the servers have.
    pub version: BufferVersion,
    /// The text of `version`.
    pub text: Rope,
}

/// One hint, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    /// Byte offset in the request's text.
    pub byte: usize,
    /// One line without control characters, with the server's padding.
    pub text: String,
}

/// The answer to an [`InlayRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlayReply {
    /// The file.
    pub path: PathBuf,
    /// The buffer version the positions are in.
    pub version: BufferVersion,
    /// The hints, or `None` when no server answered (keep what is shown).
    pub hints: Option<Vec<Hint>>,
}

fn supports(client: &LspClient) -> bool {
    let provided = client
        .capabilities()
        .inlay_hint_provider
        .as_ref()
        .is_some_and(|p| !matches!(p, InlayHintProvider::Bool(false)));
    provided || client.is_registered(InlayHintRequest::METHOD.as_str())
}

/// Asks `clients` for the hints; the first server with any wins.
pub async fn run(clients: Vec<Arc<LspClient>>, request: InlayRequest) -> InlayReply {
    let request = Arc::new(request);
    let hints = ask(clients, &request).await;
    InlayReply {
        path: request.path.clone(),
        version: request.version,
        hints,
    }
}

async fn ask(clients: Vec<Arc<LspClient>>, request: &Arc<InlayRequest>) -> Option<Vec<Hint>> {
    let path = std::path::absolute(&request.path).ok()?;
    let uri = path_to_uri(&path)?;
    let eligible: Vec<_> = clients.into_iter().filter(|c| supports(c)).collect();
    fanout::first_in_order(
        eligible,
        |client| {
            let uri = uri.clone();
            let request = Arc::clone(request);
            async move {
                let encoding = client.position_encoding();
                let params = InlayHintParams {
                    work_done_progress_params: WorkDoneProgressParams::default(),
                    text_document: TextDocumentIdentifier::new(uri.clone()),
                    range: whole(&request.text, encoding),
                };
                let asked = tokio::time::timeout(
                    REQUEST_TIMEOUT,
                    client.document_request::<InlayHintRequest>(&uri, request.version, params),
                )
                .await;
                match asked {
                    Ok(Ok(Some(found))) if !found.is_empty() => {
                        Step::Ready(Some(convert(found, &request.text, encoding)))
                    }
                    Ok(Ok(_)) => Step::Fallback(Some(Vec::new())),
                    Ok(Err(RequestError::Stale)) => {
                        Step::stale(&client, &uri, request.version, None)
                    }
                    Ok(Err(_)) | Err(_) => Step::Fallback(None),
                }
            }
        },
        None,
        Option::or,
    )
    .await
}

fn whole(text: &Rope, encoding: PositionEncoding) -> Range {
    Range::new(
        Position::new(0, 0),
        byte_to_position(text, text.len_bytes(), encoding),
    )
}

fn convert(found: Vec<InlayHint>, text: &Rope, encoding: PositionEncoding) -> Vec<Hint> {
    found
        .into_iter()
        .filter_map(|hint| {
            let label = shown(&hint)?;
            Some(Hint {
                byte: position_to_byte(text, hint.position, encoding),
                text: label,
            })
        })
        .collect()
}

/// The label as drawn, or `None` when there is nothing to see.
fn shown(hint: &InlayHint) -> Option<String> {
    let label = match &hint.label {
        Label::String(label) => label.clone(),
        Label::InlayHintLabelPartList(parts) => parts.iter().map(|p| p.value.as_str()).collect(),
    };
    let mut chars = label.chars().filter(|c| !c.is_control());
    let mut out: String = chars.by_ref().take(MAX_HINT_CHARS).collect();
    if out.trim().is_empty() {
        return None;
    }
    if chars.next().is_some() {
        out.push('…');
    }
    if hint.padding_left == Some(true) {
        out.insert(0, ' ');
    }
    if hint.padding_right == Some(true) {
        out.push(' ');
    }
    Some(out)
}

#[cfg(test)]
#[path = "inlay_tests.rs"]
mod tests;
