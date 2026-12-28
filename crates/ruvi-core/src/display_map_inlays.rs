//! Where inlay hints fall in a line and how wide they are.

use unicode_width::UnicodeWidthStr;

use super::InlaySpan;

/// The hints of the line at byte `start` with `len` bytes of content,
/// including those at its end.
pub(super) fn line_spans(spans: &[InlaySpan], start: usize, len: usize) -> &[InlaySpan] {
    let from = spans.partition_point(|s| s.pos.0 < start);
    let to = spans.partition_point(|s| s.pos.0 <= start + len);
    &spans[from..to]
}

/// Columns of the hints in `spans` whose position is in `range`.
pub(super) fn width_in(spans: &[InlaySpan], range: std::ops::Range<usize>) -> usize {
    spans
        .iter()
        .filter(|s| range.contains(&s.pos.0))
        .map(|s| s.text.width())
        .sum()
}
