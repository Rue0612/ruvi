//! Typed coordinate newtypes and UTF-8 / UTF-16 line conversion helpers.
//!
//! Mixing byte offsets, character indices, UTF-16 code-unit columns, grapheme
//! indices, and display columns is a frequent source of editor bugs. This
//! module provides distinct newtypes and safe clamping conversion helpers.

use ropey::RopeSlice;

/// Zero-based byte offset in a buffer or line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteIdx(pub usize);

/// Zero-based Unicode scalar value (`char`) index in a buffer or line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CharIdx(pub usize);

/// Zero-based UTF-16 code-unit column offset within a line (used by LSP).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Utf16Col(pub usize);

/// Zero-based extended grapheme cluster index within a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GraphemeIdx(pub usize);

/// Zero-based terminal display column offset (accounting for tabs and wide chars).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DisplayCol(pub usize);

/// Zero-based logical buffer line index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BufferRow(pub usize);

/// Zero-based visual (post-fold, post-wrap) row index in a [`crate::display_map::DisplayMap`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VisualRow(pub usize);

/// Zero-based `(row, column)` point where `column` is a byte offset within `row`,
/// matching Tree-sitter's `TSPoint` representation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextPoint {
    /// Zero-based line index.
    pub row: usize,
    /// Zero-based byte offset within `row`.
    pub column: usize,
}

impl TextPoint {
    /// Creates a new [`TextPoint`].
    #[must_use]
    pub const fn new(row: usize, column: usize) -> Self {
        Self { row, column }
    }
}

/// Position in visual (display) coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VisualPoint {
    /// Zero-based visual row.
    pub row: VisualRow,
    /// Zero-based display column on the visual row.
    pub col: DisplayCol,
}

impl VisualPoint {
    /// Creates a new [`VisualPoint`].
    #[must_use]
    pub const fn new(row: VisualRow, col: DisplayCol) -> Self {
        Self { row, col }
    }
}

/// Position in buffer line coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BufferPoint {
    /// Zero-based buffer row.
    pub row: BufferRow,
    /// Zero-based byte offset within the buffer row.
    pub byte_col: usize,
}

impl BufferPoint {
    /// Creates a new [`BufferPoint`].
    #[must_use]
    pub const fn new(row: BufferRow, byte_col: usize) -> Self {
        Self { row, byte_col }
    }
}

/// Converts a byte column offset within `line_slice` into a UTF-16 code-unit column.
///
/// If `byte_col` exceeds the line's byte length, it is clamped to the end of the line.
/// If `byte_col` falls in the middle of a multi-byte UTF-8 codepoint, it clamps down
/// to the start of that codepoint without panicking.
#[must_use]
pub fn byte_to_utf16_col(line_slice: RopeSlice<'_>, byte_col: usize) -> Utf16Col {
    let clamped_byte = byte_col.min(line_slice.len_bytes());
    let mut byte_acc = 0usize;
    let mut utf16_acc = 0usize;

    for ch in line_slice.chars() {
        let ch_bytes = ch.len_utf8();
        if byte_acc + ch_bytes > clamped_byte {
            break;
        }
        byte_acc += ch_bytes;
        utf16_acc += ch.len_utf16();
    }

    Utf16Col(utf16_acc)
}

/// Converts a UTF-16 code-unit column within `line_slice` into a byte offset.
///
/// If `utf16_col` exceeds the line's UTF-16 length, it clamps to the end of the line.
/// If `utf16_col` lands on the trailing unit of a UTF-16 surrogate pair (for 4-byte
/// UTF-8 scalar values), it clamps down to the start byte of that codepoint without
/// panicking.
#[must_use]
pub fn utf16_col_to_byte(line_slice: RopeSlice<'_>, utf16_col: Utf16Col) -> ByteIdx {
    let mut byte_acc = 0usize;
    let mut utf16_acc = 0usize;

    for ch in line_slice.chars() {
        let ch_utf16 = ch.len_utf16();
        if utf16_acc + ch_utf16 > utf16_col.0 {
            break;
        }
        utf16_acc += ch_utf16;
        byte_acc += ch.len_utf8();
    }

    ByteIdx(byte_acc)
}

/// String-slice variant of [`byte_to_utf16_col`].
#[must_use]
pub fn str_byte_to_utf16_col(line: &str, byte_col: usize) -> Utf16Col {
    let clamped_byte = byte_col.min(line.len());
    let mut byte_acc = 0usize;
    let mut utf16_acc = 0usize;

    for ch in line.chars() {
        let ch_bytes = ch.len_utf8();
        if byte_acc + ch_bytes > clamped_byte {
            break;
        }
        byte_acc += ch_bytes;
        utf16_acc += ch.len_utf16();
    }

    Utf16Col(utf16_acc)
}

/// String-slice variant of [`utf16_col_to_byte`].
#[must_use]
pub fn str_utf16_col_to_byte(line: &str, utf16_col: Utf16Col) -> ByteIdx {
    let mut byte_acc = 0usize;
    let mut utf16_acc = 0usize;

    for ch in line.chars() {
        let ch_utf16 = ch.len_utf16();
        if utf16_acc + ch_utf16 > utf16_col.0 {
            break;
        }
        utf16_acc += ch_utf16;
        byte_acc += ch.len_utf8();
    }

    ByteIdx(byte_acc)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use ropey::Rope;

    use super::*;

    #[test]
    fn utf8_utf16_clamping_mid_codepoint_and_surrogate() {
        // 'a' (1B, 1 u16), 'é' (2B, 1 u16), '🦀' (4B, 2 u16), 'z' (1B, 1 u16)
        let rope = Rope::from_str("aé🦀z");
        let line = rope.line(0);

        // 'a' ends at byte 1 -> u16 1
        assert_eq!(byte_to_utf16_col(line, 1), Utf16Col(1));
        // Mid-'é' (byte 2) clamps back to byte 1 -> u16 1
        assert_eq!(byte_to_utf16_col(line, 2), Utf16Col(1));
        // End of 'é' (byte 3) -> u16 2
        assert_eq!(byte_to_utf16_col(line, 3), Utf16Col(2));
        // Mid-'🦀' (bytes 4, 5, 6) clamp back to byte 3 -> u16 2
        assert_eq!(byte_to_utf16_col(line, 4), Utf16Col(2));
        assert_eq!(byte_to_utf16_col(line, 5), Utf16Col(2));
        assert_eq!(byte_to_utf16_col(line, 6), Utf16Col(2));
        // End of '🦀' (byte 7) -> u16 4
        assert_eq!(byte_to_utf16_col(line, 7), Utf16Col(4));
        // Past end clamps to total u16 length 5
        assert_eq!(byte_to_utf16_col(line, 999), Utf16Col(5));

        // UTF-16 -> byte: landing inside '🦀' (u16 col 3) clamps to byte 3
        assert_eq!(utf16_col_to_byte(line, Utf16Col(2)), ByteIdx(3));
        assert_eq!(utf16_col_to_byte(line, Utf16Col(3)), ByteIdx(3));
        assert_eq!(utf16_col_to_byte(line, Utf16Col(4)), ByteIdx(7));
        assert_eq!(utf16_col_to_byte(line, Utf16Col(999)), ByteIdx(8));
    }

    proptest! {
        #[test]
        fn prop_utf8_utf16_roundtrip_and_clamping(s in "\\PC*", byte_col in 0usize..256, u16_col in 0usize..256) {
            let rope = Rope::from_str(&s);
            let slice = rope.line(0);
            let line_str = slice.to_string();

            // Roundtrip at every char boundary
            for (idx, _) in line_str.char_indices() {
                let u16_c = byte_to_utf16_col(slice, idx);
                let back = utf16_col_to_byte(slice, u16_c);
                prop_assert_eq!(back, ByteIdx(idx));
            }

            // Arbitrary byte_col never panics and yields valid u16 col <= total u16 len
            let u16_res = byte_to_utf16_col(slice, byte_col);
            let total_u16: usize = line_str.chars().map(char::len_utf16).sum();
            prop_assert!(u16_res.0 <= total_u16);
            prop_assert_eq!(u16_res, str_byte_to_utf16_col(&line_str, byte_col));

            // Arbitrary u16_col never panics and always lands on a valid UTF-8 char boundary
            let byte_res = utf16_col_to_byte(slice, Utf16Col(u16_col));
            prop_assert!(byte_res.0 <= line_str.len());
            prop_assert!(line_str.is_char_boundary(byte_res.0));
            prop_assert_eq!(byte_res, str_utf16_col_to_byte(&line_str, Utf16Col(u16_col)));
        }
    }
}
