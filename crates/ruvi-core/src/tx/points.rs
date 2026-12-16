//! Byte offsets in a rope: boundary checks and `(row, column)` points.

use ropey::Rope;

use crate::coords::TextPoint;

/// Returns `true` iff `byte_idx <= rope.len_bytes()` and `byte_idx` lies on a
/// UTF-8 character boundary.
#[must_use]
pub fn is_rope_char_boundary(rope: &Rope, byte_idx: usize) -> bool {
    if byte_idx > rope.len_bytes() {
        return false;
    }
    if byte_idx == 0 || byte_idx == rope.len_bytes() {
        return true;
    }
    let (chunk, chunk_start, _, _) = rope.chunk_at_byte(byte_idx);
    chunk.is_char_boundary(byte_idx - chunk_start)
}

/// Converts a valid byte offset in `rope` into a [`TextPoint`] `(row, byte_col)`.
#[must_use]
pub fn byte_to_text_point(rope: &Rope, byte_idx: usize) -> TextPoint {
    let clamped = byte_idx.min(rope.len_bytes());
    let row = rope.byte_to_line(clamped);
    let line_start = rope.line_to_byte(row);
    TextPoint {
        row,
        column: clamped - line_start,
    }
}
