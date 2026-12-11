//! `positionEncoding` negotiation and column conversion.
//!
//! LSP positions are `(line, character)` where `character` counts code units
//! of the negotiated encoding. Ruvi offers UTF-8 first (no conversion: its
//! buffers index bytes) and UTF-16 (the LSP default that every server
//! supports), and converts with the helpers in [`ruvi_core::coords`].

use lsp_types::PositionEncodingKind;
use ruvi_core::coords::{Utf16Col, str_byte_to_utf16_col, str_utf16_col_to_byte};

/// The encoding a server and Ruvi agreed on for `Position::character`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PositionEncoding {
    /// Byte offsets (`"utf-8"`).
    Utf8,
    /// UTF-16 code units (`"utf-16"`, the LSP default).
    #[default]
    Utf16,
    /// Unicode scalar values (`"utf-32"`).
    Utf32,
}

impl PositionEncoding {
    /// Encodings Ruvi offers in `general.positionEncodings`, preferred first.
    #[must_use]
    pub fn offered() -> Vec<PositionEncodingKind> {
        vec![
            PositionEncodingKind::UTF8,
            PositionEncodingKind::UTF16,
            PositionEncodingKind::UTF32,
        ]
    }

    /// Reads the server's choice; a missing or unknown value means UTF-16.
    #[must_use]
    pub fn from_server(kind: Option<&PositionEncodingKind>) -> Self {
        match kind.map(PositionEncodingKind::as_str) {
            Some("utf-8") => Self::Utf8,
            Some("utf-32") => Self::Utf32,
            _ => Self::Utf16,
        }
    }

    /// Converts a byte column in `line` to an LSP `character`.
    ///
    /// Columns past the end clamp to the line length; a column inside a
    /// multi-byte character counts as that character's start.
    #[must_use]
    pub fn character_from_byte(self, line: &str, byte_col: usize) -> u32 {
        let byte_col = floor_char_boundary(line, byte_col);
        let units = match self {
            Self::Utf8 => byte_col,
            Self::Utf16 => str_byte_to_utf16_col(line, byte_col).0,
            Self::Utf32 => line[..byte_col].chars().count(),
        };
        u32::try_from(units).unwrap_or(u32::MAX)
    }

    /// Converts an LSP `character` in `line` to a byte column.
    ///
    /// Values past the end clamp to the line length; a value inside a
    /// character (half a surrogate pair, mid-UTF-8) snaps to its start.
    #[must_use]
    pub fn byte_from_character(self, line: &str, character: u32) -> usize {
        let character = character as usize;
        match self {
            Self::Utf8 => floor_char_boundary(line, character),
            Self::Utf16 => str_utf16_col_to_byte(line, Utf16Col(character)).0,
            Self::Utf32 => line
                .char_indices()
                .nth(character)
                .map_or(line.len(), |(byte, _)| byte),
        }
    }
}

fn floor_char_boundary(line: &str, byte_col: usize) -> usize {
    let mut col = byte_col.min(line.len());
    while !line.is_char_boundary(col) {
        col -= 1;
    }
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiation_defaults_to_utf16() {
        assert_eq!(PositionEncoding::from_server(None), PositionEncoding::Utf16);
        assert_eq!(
            PositionEncoding::from_server(Some(&PositionEncodingKind::UTF8)),
            PositionEncoding::Utf8
        );
        assert_eq!(
            PositionEncoding::from_server(Some(&PositionEncodingKind::new("latin-1"))),
            PositionEncoding::Utf16
        );
        assert_eq!(PositionEncoding::offered()[0], PositionEncodingKind::UTF8);
    }

    #[test]
    fn converts_columns_in_every_encoding() {
        // a (1 byte), é (2 bytes, 1 unit), 𝄞 (4 bytes, 2 UTF-16 units), b
        let line = "aé𝄞b";
        let bytes = [0, 1, 3, 7, 8];
        let cases = [
            (PositionEncoding::Utf8, [0, 1, 3, 7, 8]),
            (PositionEncoding::Utf16, [0, 1, 2, 4, 5]),
            (PositionEncoding::Utf32, [0, 1, 2, 3, 4]),
        ];
        for (enc, chars) in cases {
            for (byte, character) in bytes.iter().zip(chars) {
                assert_eq!(
                    enc.character_from_byte(line, *byte),
                    character,
                    "{enc:?} byte {byte}"
                );
                assert_eq!(
                    enc.byte_from_character(line, character),
                    *byte,
                    "{enc:?} char {character}"
                );
            }
        }
    }

    #[test]
    fn clamps_out_of_range_and_mid_character() {
        let line = "a𝄞";
        for enc in [
            PositionEncoding::Utf8,
            PositionEncoding::Utf16,
            PositionEncoding::Utf32,
        ] {
            assert_eq!(enc.byte_from_character(line, 99), line.len(), "{enc:?}");
            assert_eq!(
                enc.character_from_byte(line, 2),
                enc.character_from_byte(line, 1),
                "{enc:?}"
            );
        }
        assert_eq!(PositionEncoding::Utf8.byte_from_character(line, 3), 1);
    }
}
