//! `textDocument/inlayHint` for a line range of an open file: the types and
//! parameter names the editor draws inside lines.

use std::ops::Range as StdRange;
use std::path::PathBuf;
use std::sync::Arc;

use lsp_types::{
    InlayHint, InlayHintParams, InlayHintProvider, Label, TextDocumentIdentifier,
    WorkDoneProgressParams,
};
use lsp_types::{InlayHintRequest, Request};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;

use super::PositionEncoding;
use super::client::LspClient;
use super::lines::{self, LinesRequest, byte_range_for_lines, clamp_lines, line_range};
use super::position::position_to_byte;

/// Longest hint shown, in characters; a longer one ends in `…`.
pub const MAX_HINT_CHARS: usize = 40;

/// One hint, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    /// Byte offset in the request's text.
    pub byte: usize,
    /// One line without control characters, with the server's padding.
    pub text: String,
}

/// The answer to an [`LinesRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlayReply {
    /// The file.
    pub path: PathBuf,
    /// The buffer version the positions are in.
    pub version: BufferVersion,
    /// Clamped half-open 0-based line range that was queried.
    pub lines: StdRange<usize>,
    /// Byte range in `version`'s text covered by [`Self::lines`].
    pub byte_range: StdRange<usize>,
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
pub async fn run(clients: Vec<Arc<LspClient>>, request: LinesRequest) -> InlayReply {
    let request = Arc::new(request);
    let lines = clamp_lines(&request.text, &request.lines);
    let byte_range = byte_range_for_lines(&request.text, &lines);
    let hints = ask(clients, &request).await;
    InlayReply {
        path: request.path.clone(),
        version: request.version,
        lines,
        byte_range,
        hints,
    }
}

async fn ask(clients: Vec<Arc<LspClient>>, request: &Arc<LinesRequest>) -> Option<Vec<Hint>> {
    let eligible = clients.into_iter().filter(|c| supports(c)).collect();
    lines::first_answer(eligible, request, |client, uri, request| async move {
        let encoding = client.position_encoding();
        let params = InlayHintParams {
            work_done_progress_params: WorkDoneProgressParams::default(),
            text_document: TextDocumentIdentifier::new(uri.clone()),
            range: line_range(&request.text, &request.lines, encoding),
        };
        let found = client
            .document_request::<InlayHintRequest>(&uri, request.version, params)
            .await?;
        Ok(convert(found.unwrap_or_default(), &request.text, encoding))
    })
    .await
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
