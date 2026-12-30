//! A box with a list at the left and a file's text at the right: the searches
//! and the file tree share its shape.

use ruvi_core::layout::Rect;

use super::Block;

/// The smallest screen with room for it, in columns and rows.
const MIN_SIZE: (u16, u16) = (90, 16);
/// Tenths of the screen's columns the box takes, and the most it takes.
const COLS: (u16, u16) = (9, 180);
/// The screen's rows above the box are one in this many.
const TOP_SHARE: u16 = 10;
/// Rows left under the box.
const BELOW: u16 = 3;
/// Fifths of the box's columns the list takes.
const LIST_FIFTHS: u16 = 2;
/// Blank columns between the list and the text.
const GAP: u16 = 3;

/// The parts of such a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beside {
    /// The list's column, from the box's first row of content.
    pub list: Rect,
    /// The columns a selected row of the list fills.
    pub row: Rect,
    /// Where the file's text goes: from the title down.
    pub text: Rect,
}

/// The box on a screen of `cols` x `rows`, or `None` where it does not fit.
#[must_use]
pub fn beside_area(cols: u16, rows: u16) -> Option<Rect> {
    if cols < MIN_SIZE.0 || rows < MIN_SIZE.1 {
        return None;
    }
    let width = (cols / 10 * COLS.0).min(COLS.1);
    let top = rows / TOP_SHARE;
    Some(Rect {
        row: top,
        col: (cols - width) / 2,
        width,
        height: rows - top - BELOW,
    })
}

/// Splits `block`'s content, drawn over `area`, into the list and the text.
#[must_use]
pub fn split_beside(area: Rect, block: &Block<'_>) -> Beside {
    let inner = block.content(area);
    let list_cols = inner.width / 5 * LIST_FIFTHS;
    let text_at = list_cols + GAP;
    // The first row of the box is empty, and the title is on the second.
    let text_top = area.row + 1;
    let list = Rect {
        width: list_cols,
        ..inner
    };
    Beside {
        list,
        row: Rect {
            width: (list.col + list_cols + 1).saturating_sub(area.col),
            ..area
        },
        text: Rect {
            row: text_top,
            col: inner.col + text_at,
            width: inner.width.saturating_sub(text_at),
            height: (inner.row + inner.height).saturating_sub(text_top),
        },
    }
}
