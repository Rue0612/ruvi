//! `textDocument/documentHighlight`: where the open file uses what is under the
//! cursor.

use std::ops::Range;

use lsp_types::{
    DocumentHighlight, DocumentHighlightParams, DocumentHighlightRequest, PartialResultParams,
    TextDocumentPositionParams, Uri, WorkDoneProgressParams,
};
use ropey::Rope;

use super::client::LspClient;
use super::navigate::{MAX_LOCATIONS, NavOutcome, NavRequest};
use super::position::position_to_byte;
use super::{PositionEncoding, RequestError};

/// Asks `client` for the uses of what is at `at`.
pub(super) async fn ask(
    client: &LspClient,
    uri: &Uri,
    request: &NavRequest,
    at: TextDocumentPositionParams,
) -> Result<NavOutcome, RequestError> {
    let params = DocumentHighlightParams {
        text_document_position_params: at,
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };
    let found = client
        .document_request::<DocumentHighlightRequest>(uri, request.version, params)
        .await?
        .unwrap_or_default();
    let found = uses(&found, &request.text, client.position_encoding());
    Ok(if found.is_empty() {
        NavOutcome::Nothing
    } else {
        NavOutcome::Uses(found)
    })
}

/// The bytes of `text` that `found` names, without empty ranges.
fn uses(found: &[DocumentHighlight], text: &Rope, encoding: PositionEncoding) -> Vec<Range<usize>> {
    let byte = |position| position_to_byte(text, position, encoding);
    found
        .iter()
        .take(MAX_LOCATIONS)
        .map(|one| byte(one.range.start)..byte(one.range.end))
        .filter(|range| !range.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn uses_become_bytes_and_empty_ones_are_left_out() {
        let text = Rope::from_str("let \u{e9} = 1;\n\u{e9} + \u{e9}\n");
        let at = |line: u32, from: u32, to: u32| {
            json!({"range": {"start": {"line": line, "character": from},
                             "end": {"line": line, "character": to}}})
        };
        let answer = json!([
            at(0, 4, 5),
            at(1, 4, 5),
            at(1, 2, 2),
            at(1, 3, 1),
            at(9, 0, 1)
        ]);
        let answer: Vec<DocumentHighlight> = serde_json::from_value(answer).unwrap();
        // Characters are UTF-16 units; the \u{e9} has two bytes.
        assert_eq!(
            uses(&answer, &text, PositionEncoding::Utf16),
            [4..6, 17..19]
        );
    }
}
