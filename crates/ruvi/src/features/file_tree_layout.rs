//! Where the file tree's box and its parts are. Drawing and the mouse both
//! read this, so a click lands on what is shown.

use ruvi_core::layout::Rect;
use ruvi_tui::ui::{Block, KeyHint};

use super::FileTree;

/// Widest and narrowest box.
const MAX_WIDTH: u16 = 68;
const MIN_WIDTH: u16 = 30;
/// Share of the screen's width the box takes, in percent.
const WIDTH_PERCENT: u32 = 70;
/// Rows of the screen left above and below the tallest box.
const SCREEN_MARGIN: u16 = 4;
/// Shortest screen with empty rows inside the box.
const AIRY_ROWS: u16 = 16;
/// Rows of the filter field and the blank row under it.
const FILTER_ROWS: u16 = 2;

/// The box on the screen, and its parts.
pub(super) struct Layout {
    /// The whole box.
    pub(super) area: Rect,
    /// Whether empty rows separate its parts.
    pub(super) airy: bool,
    /// The row of the filter field, when it is shown.
    pub(super) filter: Option<u16>,
    /// The rows of the entries.
    pub(super) list: Rect,
    /// The first row of the messages under the entries.
    pub(super) note: u16,
    /// Rows of those messages.
    pub(super) note_rows: u16,
}

impl FileTree {
    /// The box on a screen of `cols` x `rows`.
    pub(super) fn layout(&self, cols: u16, rows: u16) -> Layout {
        let airy = rows >= AIRY_ROWS;
        let scaled = u16::try_from(u32::from(cols) * WIDTH_PERCENT / 100).unwrap_or(MAX_WIDTH);
        let width = scaled.clamp(MIN_WIDTH.min(cols), MAX_WIDTH.min(cols));
        let max_height = rows
            .saturating_sub(SCREEN_MARGIN)
            .max(SCREEN_MARGIN)
            .min(rows);

        let filter_rows = if self.shows_filter() { FILTER_ROWS } else { 0 };
        let notes = self.note_rows();
        let entries = u16::try_from(self.entries.len()).unwrap_or(u16::MAX).max(1);
        // A blank row sets a prompt or message apart from the entries.
        let gap = u16::from(airy && notes > 0);
        let content = entries.saturating_add(filter_rows + gap + notes);

        let keys: &[KeyHint] = &[("", "")];
        let block = Block {
            title: " ",
            keys,
            airy,
            ..Block::default()
        };
        let height = block.size(0, usize::from(content)).1.min(max_height);
        let area = Rect {
            row: rows.saturating_sub(max_height) / 2,
            col: cols.saturating_sub(width) / 2,
            width,
            height,
        };
        let inner = block.content(area);
        let note_rows = notes.min(inner.height);
        let filter_rows = filter_rows.min(inner.height.saturating_sub(note_rows));
        let gap = gap.min(inner.height.saturating_sub(note_rows + filter_rows));
        let list = Rect {
            row: inner.row.saturating_add(filter_rows),
            height: inner.height - filter_rows - note_rows - gap,
            ..inner
        };
        Layout {
            area,
            airy,
            filter: (filter_rows > 0).then_some(inner.row),
            list,
            note: list.row.saturating_add(list.height + gap),
            note_rows,
        }
    }
}
