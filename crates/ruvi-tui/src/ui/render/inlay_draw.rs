//! Draws inlay hints inside a row's text.

use std::ops::Range;

use ruvi_core::display_map::{InlaySpan, VisualRowEntry};

use super::*;

/// The hints of one visual row.
pub(super) struct RowHints<'a> {
    /// Byte of the text where the row's line starts.
    line_start: usize,
    /// First byte of the line shown on this visual row.
    row_start: usize,
    spans: &'a [InlaySpan],
}

impl<'a> RowHints<'a> {
    pub(super) fn new(pane: &PaneView<'a>, entry: &VisualRowEntry) -> Self {
        let (line_start, spans) = pane.display_map.row_inlays(pane.rope, entry.buffer_row.0);
        Self {
            line_start,
            row_start: entry.byte_range.start,
            spans,
        }
    }

    fn within(&self, bytes: Range<usize>) -> impl Iterator<Item = &'a InlaySpan> {
        let (from, to) = (self.line_start + bytes.start, self.line_start + bytes.end);
        self.spans
            .iter()
            .filter(move |s| from <= s.pos.0 && s.pos.0 < to)
    }

    /// Columns the hints of this row before line byte `end` take.
    pub(super) fn width_before(&self, end: usize) -> usize {
        self.within(self.row_start..end.max(self.row_start))
            .map(|s| s.text.width())
            .sum()
    }

    /// Draws the hints of line bytes `bytes` from display column `vis_col` of
    /// a row whose columns are `(left, right, first screen column)`; returns
    /// the column after them.
    pub(super) fn draw(
        &self,
        grid: &mut CellGrid,
        row: u16,
        (left, right, screen): (usize, usize, u16),
        bytes: Range<usize>,
        mut vis_col: usize,
        theme: &UiTheme,
    ) -> usize {
        for span in self.within(bytes) {
            for g in span.text.graphemes(true) {
                let width = g.width();
                if width > 0 && vis_col >= left && vis_col + width <= right {
                    let col = screen + u16::try_from(vis_col - left).unwrap_or(0);
                    let (fg, bg) = (theme.inlay_hint_fg, theme.inlay_hint_bg);
                    let mods = CellModifiers::ITALIC.union(CellModifiers::MARKED_SUBTLE);
                    grid.set_cell(row, col, g, fg, bg, None, mods);
                    if width == 2 {
                        grid.set_continuation(row, col + 1, fg, bg, None, mods);
                    }
                }
                vis_col += width;
            }
        }
        vis_col
    }
}
