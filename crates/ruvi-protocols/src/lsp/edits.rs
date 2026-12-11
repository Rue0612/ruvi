//! Text edits over a document snapshot, and formatting.
//!
//! These helpers resolve and apply `TextEdit` lists (formatting results,
//! code actions, renames) the way servers expect: all ranges refer to the
//! original text, and edits that start at the same position are applied in
//! the order given. Positions convert through [`super::position`].

use std::time::Duration;

use lsp_types::request::Formatting;
use lsp_types::{
    DocumentFormattingParams, FormattingOptions, OneOf, TextDocumentIdentifier, TextEdit, Uri,
    WorkDoneProgressParams,
};
use ropey::Rope;
use ruvi_core::tx::BufferVersion;
use thiserror::Error;

use super::client::LspClient;
use super::connection::RequestError;
use super::encoding::PositionEncoding;
use super::position::position_to_byte;

/// Format-on-save timeout, as `timeout_ms = 500` in Rue's conform setup.
pub const FORMAT_ON_SAVE_TIMEOUT: Duration = Duration::from_millis(500);

/// Why edits could not be applied.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum EditError {
    /// Two edits overlap, which LSP forbids.
    #[error("overlapping edits at line {line}")]
    Overlap {
        /// 0-based line where the second edit starts.
        line: u32,
    },
    /// An edit's end is before its start.
    #[error("edit range ends before it starts at line {line}")]
    Reversed {
        /// 0-based start line.
        line: u32,
    },
}

/// A text edit resolved to bytes of the original text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ByteEdit {
    /// Byte range in the original text that is replaced.
    pub range: std::ops::Range<usize>,
    /// Replacement text.
    pub new_text: String,
}

/// Resolves `edits` to byte ranges of `text`, sorted by position, with
/// same-position edits kept in their original order.
///
/// # Errors
/// [`EditError`] if an edit is reversed or two edits overlap.
pub fn resolve_edits(
    text: &Rope,
    edits: &[TextEdit],
    encoding: PositionEncoding,
) -> Result<Vec<ByteEdit>, EditError> {
    let mut resolved: Vec<(u32, ByteEdit)> = Vec::with_capacity(edits.len());
    for edit in edits {
        let start = position_to_byte(text, edit.range.start, encoding);
        let end = position_to_byte(text, edit.range.end, encoding);
        if end < start {
            return Err(EditError::Reversed {
                line: edit.range.start.line,
            });
        }
        resolved.push((
            edit.range.start.line,
            ByteEdit {
                range: start..end,
                new_text: edit.new_text.clone(),
            },
        ));
    }
    // Stable: equal starts keep the server's order.
    resolved.sort_by_key(|(_, e)| (e.range.start, e.range.end));
    for pair in resolved.windows(2) {
        let (a, b) = (&pair[0].1, &pair[1].1);
        if b.range.start < a.range.end {
            return Err(EditError::Overlap { line: pair[1].0 });
        }
    }
    Ok(resolved.into_iter().map(|(_, e)| e).collect())
}

/// Applies `edits` to `text` and returns the new text.
///
/// The input is untouched: ropes share their unchanged chunks, so the copy
/// costs `O(log n)` per edit rather than a copy of the document.
///
/// # Errors
/// [`EditError`] if an edit is reversed or two edits overlap.
pub fn apply_text_edits(
    text: &Rope,
    edits: &[TextEdit],
    encoding: PositionEncoding,
) -> Result<Rope, EditError> {
    let resolved = resolve_edits(text, edits, encoding)?;
    let mut out = text.clone();
    // Back to front, so earlier offsets stay valid.
    for edit in resolved.iter().rev() {
        let start = out.byte_to_char(edit.range.start);
        let end = out.byte_to_char(edit.range.end);
        out.remove(start..end);
        out.insert(start, &edit.new_text);
    }
    Ok(out)
}

/// Why formatting produced no edits.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum FormatError {
    /// The server does not format documents (fall back to the next formatter).
    #[error("the language server does not format documents")]
    Unsupported,
    /// The server took longer than the timeout; the buffer is saved as is.
    #[error("formatting timed out")]
    TimedOut,
    /// The request failed or the document changed meanwhile.
    #[error(transparent)]
    Request(#[from] RequestError),
}

/// Asks `client` to format the document at `version`, giving up after
/// `timeout` (dropping the request sends `$/cancelRequest`).
///
/// Returns the edits to apply with [`apply_text_edits`] (possibly empty).
///
/// # Errors
/// [`FormatError::Unsupported`] if the server lacks `documentFormattingProvider`,
/// [`FormatError::TimedOut`], or [`FormatError::Request`] (including
/// [`RequestError::Stale`] when the buffer changed while formatting).
pub async fn format_document(
    client: &LspClient,
    uri: &Uri,
    version: BufferVersion,
    options: FormattingOptions,
    timeout: Duration,
) -> Result<Vec<TextEdit>, FormatError> {
    let supported = match &client.capabilities().document_formatting_provider {
        Some(OneOf::Left(enabled)) => *enabled,
        Some(OneOf::Right(_)) => true,
        None => false,
    };
    if !supported {
        return Err(FormatError::Unsupported);
    }
    let params = DocumentFormattingParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        options,
        work_done_progress_params: WorkDoneProgressParams::default(),
    };
    let request = client.document_request::<Formatting>(uri, version, params);
    match tokio::time::timeout(timeout, request).await {
        Err(_) => Err(FormatError::TimedOut),
        Ok(result) => Ok(result?.unwrap_or_default()),
    }
}

/// `FormattingOptions` from the buffer's indentation settings.
#[must_use]
pub fn formatting_options(tab_size: u32, insert_spaces: bool) -> FormattingOptions {
    FormattingOptions {
        tab_size,
        insert_spaces,
        ..FormattingOptions::default()
    }
}

#[cfg(test)]
mod tests {
    use lsp_types::{Position, Range};

    use super::*;

    fn apply(
        text: &str,
        edits: &[TextEdit],
        encoding: PositionEncoding,
    ) -> Result<String, EditError> {
        apply_text_edits(&Rope::from_str(text), edits, encoding).map(String::from)
    }

    fn edit(sl: u32, sc: u32, el: u32, ec: u32, text: &str) -> TextEdit {
        TextEdit {
            range: Range::new(Position::new(sl, sc), Position::new(el, ec)),
            new_text: text.into(),
        }
    }

    #[test]
    fn applies_edits_against_the_original_text() {
        let text = "fn  main(){\nlet x=1;\n}\n";
        // As rustfmt via rust-analyzer would answer, in arbitrary order.
        let edits = vec![
            edit(1, 0, 1, 0, "    "),
            edit(0, 2, 0, 4, " "),
            edit(1, 5, 1, 6, " = "),
            edit(0, 10, 0, 10, " "),
        ];
        assert_eq!(
            apply(text, &edits, PositionEncoding::Utf16).unwrap(),
            "fn main() {\n    let x = 1;\n}\n"
        );
        assert_eq!(apply(text, &[], PositionEncoding::Utf16).unwrap(), text);
    }

    #[test]
    fn same_position_inserts_keep_their_order_and_whole_document_replace_works() {
        let text = "ab";
        let edits = vec![
            edit(0, 1, 0, 1, "1"),
            edit(0, 1, 0, 1, "2"),
            edit(0, 0, 0, 2, ""),
        ];
        assert!(matches!(
            apply(text, &edits, PositionEncoding::Utf8),
            Err(EditError::Overlap { .. })
        ));
        let edits = vec![edit(0, 1, 0, 1, "1"), edit(0, 1, 0, 1, "2")];
        assert_eq!(apply(text, &edits, PositionEncoding::Utf8).unwrap(), "a12b");
        // jsonls/taplo often replace everything with one edit ending past the end.
        let all = vec![edit(0, 0, 99, 0, "{\n  \"a\": 1\n}\n")];
        assert_eq!(
            apply("{\"a\":1}", &all, PositionEncoding::Utf16).unwrap(),
            "{\n  \"a\": 1\n}\n"
        );
    }

    #[test]
    fn multibyte_edits_use_the_negotiated_encoding() {
        let text = "let s = \"𝄞é\";";
        // Replace é: UTF-16 columns 11..12, UTF-8 bytes 13..15.
        let utf16 = [edit(0, 11, 0, 12, "e")];
        let utf8 = [edit(0, 13, 0, 15, "e")];
        let want = "let s = \"𝄞e\";";
        assert_eq!(apply(text, &utf16, PositionEncoding::Utf16).unwrap(), want);
        assert_eq!(apply(text, &utf8, PositionEncoding::Utf8).unwrap(), want);
    }

    #[test]
    fn rejects_reversed_ranges() {
        assert_eq!(
            apply("abc", &[edit(0, 2, 0, 1, "")], PositionEncoding::Utf8),
            Err(EditError::Reversed { line: 0 })
        );
    }
}
