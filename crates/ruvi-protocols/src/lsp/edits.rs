//! Positions and text edits over whole-document text, and formatting.
//!
//! LSP positions are `(line, character)` in the negotiated
//! [`PositionEncoding`]; Ruvi buffers index bytes. These helpers convert
//! between the two on a `&str` snapshot of the document and apply
//! `TextEdit` lists (formatting results, code actions, renames) the way
//! servers expect: all ranges refer to the original text, and edits that
//! start at the same position are applied in the order given.

use std::time::Duration;

use lsp_types::request::Formatting;
use lsp_types::{
    DocumentFormattingParams, FormattingOptions, OneOf, Position, Range, TextDocumentIdentifier,
    TextEdit, Uri, WorkDoneProgressParams,
};
use ruvi_core::tx::BufferVersion;
use thiserror::Error;

use super::client::LspClient;
use super::connection::RequestError;
use super::encoding::PositionEncoding;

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

/// Byte offset where each line starts (always at least one entry).
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect()
}

/// The content of line `idx` (without `\n` or `\r\n`) and its start byte.
fn line_at<'a>(text: &'a str, starts: &[usize], idx: usize) -> (&'a str, usize) {
    let start = starts[idx];
    let end = starts.get(idx + 1).map_or(text.len(), |next| next - 1);
    let line = &text[start..end];
    (line.strip_suffix('\r').unwrap_or(line), start)
}

/// Converts an LSP position to a byte offset in `text`.
///
/// Lines past the end clamp to the end of the text; characters past the end
/// of a line clamp to the end of that line (before its line break).
#[must_use]
pub fn position_to_byte(text: &str, position: Position, encoding: PositionEncoding) -> usize {
    let starts = line_starts(text);
    position_to_byte_with(text, &starts, position, encoding)
}

fn position_to_byte_with(
    text: &str,
    starts: &[usize],
    position: Position,
    encoding: PositionEncoding,
) -> usize {
    let line = position.line as usize;
    if line >= starts.len() {
        return text.len();
    }
    let (content, start) = line_at(text, starts, line);
    start + encoding.byte_from_character(content, position.character)
}

/// Converts a byte offset in `text` to an LSP position (clamped to the text).
#[must_use]
pub fn byte_to_position(text: &str, byte: usize, encoding: PositionEncoding) -> Position {
    let byte = byte.min(text.len());
    let starts = line_starts(text);
    let line = starts.partition_point(|&s| s <= byte) - 1;
    let (content, start) = line_at(text, &starts, line);
    let col = (byte - start).min(content.len());
    Position::new(
        u32::try_from(line).unwrap_or(u32::MAX),
        encoding.character_from_byte(content, col),
    )
}

/// Converts an LSP range to a byte range in `text`.
#[must_use]
pub fn range_to_bytes(
    text: &str,
    range: Range,
    encoding: PositionEncoding,
) -> std::ops::Range<usize> {
    let starts = line_starts(text);
    position_to_byte_with(text, &starts, range.start, encoding)
        ..position_to_byte_with(text, &starts, range.end, encoding)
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
    text: &str,
    edits: &[TextEdit],
    encoding: PositionEncoding,
) -> Result<Vec<ByteEdit>, EditError> {
    let starts = line_starts(text);
    let mut resolved: Vec<(u32, ByteEdit)> = Vec::with_capacity(edits.len());
    for edit in edits {
        let start = position_to_byte_with(text, &starts, edit.range.start, encoding);
        let end = position_to_byte_with(text, &starts, edit.range.end, encoding);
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
/// # Errors
/// [`EditError`] if an edit is reversed or two edits overlap.
pub fn apply_text_edits(
    text: &str,
    edits: &[TextEdit],
    encoding: PositionEncoding,
) -> Result<String, EditError> {
    let resolved = resolve_edits(text, edits, encoding)?;
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for edit in &resolved {
        out.push_str(&text[cursor..edit.range.start]);
        out.push_str(&edit.new_text);
        cursor = edit.range.end;
    }
    out.push_str(&text[cursor..]);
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
    use super::*;

    fn edit(sl: u32, sc: u32, el: u32, ec: u32, text: &str) -> TextEdit {
        TextEdit {
            range: Range::new(Position::new(sl, sc), Position::new(el, ec)),
            new_text: text.into(),
        }
    }

    #[test]
    fn positions_round_trip_across_lines_and_encodings() {
        let text = "fn é() {\r\n    𝄞\n}";
        for enc in [
            PositionEncoding::Utf8,
            PositionEncoding::Utf16,
            PositionEncoding::Utf32,
        ] {
            for byte in [0, 3, 5, 12, 16, 20, text.len()] {
                if !text.is_char_boundary(byte) {
                    continue;
                }
                let pos = byte_to_position(text, byte, enc);
                assert_eq!(
                    position_to_byte(text, pos, enc),
                    byte,
                    "{enc:?} byte {byte} -> {pos:?}"
                );
            }
        }
        // The \r of a CRLF is part of the line break.
        assert_eq!(
            byte_to_position(text, 10, PositionEncoding::Utf8),
            Position::new(0, 9)
        );
        assert_eq!(
            position_to_byte(text, Position::new(0, 99), PositionEncoding::Utf8),
            9
        );
        assert_eq!(
            position_to_byte(text, Position::new(9, 0), PositionEncoding::Utf8),
            text.len()
        );
        assert_eq!(
            byte_to_position(text, 15, PositionEncoding::Utf16),
            Position::new(1, 4)
        );
        assert_eq!(
            byte_to_position(text, 19, PositionEncoding::Utf16),
            Position::new(1, 6)
        );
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
            apply_text_edits(text, &edits, PositionEncoding::Utf16).unwrap(),
            "fn main() {\n    let x = 1;\n}\n"
        );
        assert_eq!(
            apply_text_edits(text, &[], PositionEncoding::Utf16).unwrap(),
            text
        );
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
            apply_text_edits(text, &edits, PositionEncoding::Utf8),
            Err(EditError::Overlap { .. })
        ));
        let edits = vec![edit(0, 1, 0, 1, "1"), edit(0, 1, 0, 1, "2")];
        assert_eq!(
            apply_text_edits(text, &edits, PositionEncoding::Utf8).unwrap(),
            "a12b"
        );
        // jsonls/taplo often replace everything with one edit ending past the end.
        let all = vec![edit(0, 0, 99, 0, "{\n  \"a\": 1\n}\n")];
        assert_eq!(
            apply_text_edits("{\"a\":1}", &all, PositionEncoding::Utf16).unwrap(),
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
        assert_eq!(
            apply_text_edits(text, &utf16, PositionEncoding::Utf16).unwrap(),
            want
        );
        assert_eq!(
            apply_text_edits(text, &utf8, PositionEncoding::Utf8).unwrap(),
            want
        );
    }

    #[test]
    fn rejects_reversed_ranges() {
        assert_eq!(
            apply_text_edits("abc", &[edit(0, 2, 0, 1, "")], PositionEncoding::Utf8),
            Err(EditError::Reversed { line: 0 })
        );
    }
}
