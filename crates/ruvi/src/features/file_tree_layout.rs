//! Where the file tree's box and its parts are. Drawing and the mouse both
//! read this, so a click lands on what is shown.

use ruvi_core::layout::Rect;
use ruvi_tui::ui::{Block, KeyHint, beside_area, split_beside};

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
    /// The columns a selected row fills.
    pub(super) row: Rect,
    /// Where the selected file's text goes.
    pub(super) text: Option<Rect>,
    /// The first row of the messages under the entries.
    pub(super) note: u16,
    /// Rows of those messages.
    pub(super) note_rows: u16,
}

impl FileTree {
    /// The box on a screen of `cols` x `rows`.
    pub(super) fn layout(&self, cols: u16, rows: u16) -> Layout {
        if let Some(panel) = self.side.dock() {
            return self.parts(panel, panel.height >= AIRY_ROWS);
        }
        let airy = rows >= AIRY_ROWS;
        let beside = self.preview.is_shown().then(|| beside_area(cols, rows));
        if let Some(area) = beside.flatten() {
            // As tall as the screen allows, whatever the list holds.
            let split = split_beside(area, &Self::block(airy));
            return Layout {
                row: split.row,
                text: Some(split.text),
                ..self.column(area, airy, split.list)
            };
        }
        let scaled = u16::try_from(u32::from(cols) * WIDTH_PERCENT / 100).unwrap_or(MAX_WIDTH);
        let width = scaled.clamp(MIN_WIDTH.min(cols), MAX_WIDTH.min(cols));
        let max_height = rows
            .saturating_sub(SCREEN_MARGIN)
            .max(SCREEN_MARGIN)
            .min(rows);

        let content = self.content_rows(airy, width);

        let height = Self::block(airy).size(0, content).1.min(max_height);
        let area = Rect {
            row: rows.saturating_sub(max_height) / 2,
            col: cols.saturating_sub(width) / 2,
            width,
            height,
        };
        self.parts(area, airy)
    }

    /// Rows of the filter field, the gap before the messages, and the
    /// messages, in a list `columns` wide.
    fn extra(&self, airy: bool, columns: u16) -> (u16, u16, u16) {
        let filter_rows = if self.shows_filter() { FILTER_ROWS } else { 0 };
        let notes = self.note_rows(columns);
        // A blank row sets a prompt or message apart from the entries.
        (filter_rows, u16::from(airy && notes > 0), notes)
    }

    fn content_rows(&self, airy: bool, width: u16) -> usize {
        let shape = Rect {
            width,
            ..Rect::default()
        };
        let columns = Self::block(airy).content(shape).width;
        let (filter_rows, gap, notes) = self.extra(airy, columns);
        let entries = u16::try_from(self.entries.len()).unwrap_or(u16::MAX).max(1);
        usize::from(entries.saturating_add(filter_rows + gap + notes))
    }

    /// A block with a title and keys, for its measures.
    fn block(airy: bool) -> Block<'static> {
        const KEYS: &[KeyHint<'static>] = &[("", "")];
        Block {
            title: " ",
            keys: KEYS,
            airy,
            ..Block::default()
        }
    }

    /// The parts of a box or sidebar that fills `area`.
    fn parts(&self, area: Rect, airy: bool) -> Layout {
        self.column(area, airy, Self::block(airy).content(area))
    }

    /// The parts of the list in the columns `inner` of the box `area`.
    fn column(&self, area: Rect, airy: bool, inner: Rect) -> Layout {
        let (filter_rows, gap, notes) = self.extra(airy, inner.width);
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
            row: area,
            text: None,
            note: list.row.saturating_add(list.height + gap),
            note_rows,
        }
    }
}
