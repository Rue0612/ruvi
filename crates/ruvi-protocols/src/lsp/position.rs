//! Conversions between LSP positions and byte offsets of a [`Rope`].
//!
//! LSP positions are `(line, character)` in the negotiated
//! [`PositionEncoding`]; Ruvi buffers index bytes. The rope already indexes
//! lines, so a conversion costs `O(log n)` to find the line plus the length
//! of that one line, instead of a scan of the whole document.
//!
//! Lines are the rope's lines. They match the LSP definition, where only LF,
//! CR and CRLF end a line, when `ropey` is built without its `unicode_lines`
//! feature; with it, U+2028 and other Unicode breaks split lines too.

use std::borrow::Cow;
use std::ops::Range;

use lsp_types::{Position, Range as LspRange};
use ropey::Rope;

use super::encoding::PositionEncoding;

/// The content of line `idx` without its line break, and its start byte.
///
/// `idx` must be a valid line index of `text`.
fn line_content(text: &Rope, idx: usize) -> (Cow<'_, str>, usize) {
    let start = text.line_to_byte(idx);
    let line = text.line(idx);
    // Every line but the last ends with exactly one line break, whatever
    // characters the rope's features count as one.
    let break_len = if idx + 1 < text.len_lines() {
        let len = line.len_chars();
        let last = line.char(len - 1);
        if last == '\n' && len >= 2 && line.char(len - 2) == '\r' {
            2
        } else {
            last.len_utf8()
        }
    } else {
        0
    };
    let content = line.byte_slice(..line.len_bytes() - break_len);
    (content.into(), start)
}

/// Converts an LSP position to a byte offset in `text`.
///
/// Lines past the end clamp to the end of the text; characters past the end
/// of a line clamp to the end of that line (before its line break).
#[must_use]
pub fn position_to_byte(text: &Rope, position: Position, encoding: PositionEncoding) -> usize {
    let line = position.line as usize;
    if line >= text.len_lines() {
        return text.len_bytes();
    }
    let (content, start) = line_content(text, line);
    start + encoding.byte_from_character(&content, position.character)
}

/// Converts a byte offset in `text` to an LSP position (clamped to the text).
///
/// An offset inside a line break maps to the end of that line.
#[must_use]
pub fn byte_to_position(text: &Rope, byte: usize, encoding: PositionEncoding) -> Position {
    let byte = byte.min(text.len_bytes());
    let line = text.byte_to_line(byte);
    let (content, start) = line_content(text, line);
    let col = (byte - start).min(content.len());
    Position::new(
        u32::try_from(line).unwrap_or(u32::MAX),
        encoding.character_from_byte(&content, col),
    )
}

/// Converts an LSP range to a byte range in `text`.
#[must_use]
pub fn range_to_bytes(text: &Rope, range: LspRange, encoding: PositionEncoding) -> Range<usize> {
    position_to_byte(text, range.start, encoding)..position_to_byte(text, range.end, encoding)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENCODINGS: [PositionEncoding; 3] = [
        PositionEncoding::Utf8,
        PositionEncoding::Utf16,
        PositionEncoding::Utf32,
    ];

    #[test]
    fn positions_round_trip_across_lines_and_encodings() {
        let s = "fn é() {\r\n    𝄞\n}";
        let text = Rope::from_str(s);
        for enc in ENCODINGS {
            for byte in [0, 3, 5, 12, 16, 20, s.len()] {
                if !s.is_char_boundary(byte) {
                    continue;
                }
                let pos = byte_to_position(&text, byte, enc);
                assert_eq!(
                    position_to_byte(&text, pos, enc),
                    byte,
                    "{enc:?} byte {byte} -> {pos:?}"
                );
            }
        }
        // The \r of a CRLF is part of the line break.
        assert_eq!(
            byte_to_position(&text, 10, PositionEncoding::Utf8),
            Position::new(0, 9)
        );
        assert_eq!(
            position_to_byte(&text, Position::new(0, 99), PositionEncoding::Utf8),
            9
        );
        assert_eq!(
            position_to_byte(&text, Position::new(9, 0), PositionEncoding::Utf8),
            s.len()
        );
        assert_eq!(
            byte_to_position(&text, 15, PositionEncoding::Utf16),
            Position::new(1, 4)
        );
        assert_eq!(
            byte_to_position(&text, 19, PositionEncoding::Utf16),
            Position::new(1, 6)
        );
    }

    #[test]
    fn a_lone_carriage_return_ends_a_line() {
        let text = Rope::from_str("ab\rcd");
        let pos = Position::new(1, 1);
        assert_eq!(position_to_byte(&text, pos, PositionEncoding::Utf8), 4);
        assert_eq!(byte_to_position(&text, 4, PositionEncoding::Utf8), pos);
        assert_eq!(
            position_to_byte(&text, Position::new(0, 9), PositionEncoding::Utf8),
            2
        );
    }

    #[test]
    fn the_empty_line_after_a_final_newline_exists() {
        let text = Rope::from_str("a\n");
        assert_eq!(
            byte_to_position(&text, 2, PositionEncoding::Utf16),
            Position::new(1, 0)
        );
        assert_eq!(
            position_to_byte(&text, Position::new(1, 5), PositionEncoding::Utf16),
            2
        );
        let empty = Rope::new();
        assert_eq!(
            byte_to_position(&empty, 7, PositionEncoding::Utf8),
            Position::new(0, 0)
        );
    }

    #[test]
    fn lines_spanning_rope_chunks_convert_like_short_ones() {
        // Long enough that the rope splits it into several chunks.
        let long = "é𝄞x".repeat(4_000);
        let s = format!("head\n{long}\ntail");
        let text = Rope::from_str(&s);
        assert!(text.chunks().count() > 1);
        let byte = 5 + long.len() - 1;
        for enc in ENCODINGS {
            let pos = byte_to_position(&text, byte, enc);
            assert_eq!(pos.line, 1);
            assert_eq!(position_to_byte(&text, pos, enc), byte);
        }
        assert_eq!(
            byte_to_position(&text, s.len(), PositionEncoding::Utf8),
            Position::new(2, 4)
        );
    }
}
