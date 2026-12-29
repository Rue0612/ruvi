//! Where the parts of a search go on the screen. Its default is a palette near
//! the top, only as tall as its results. With a preview, the box takes most of
//! the screen and stays as it is, whatever the results.

use ruvi_core::layout::Rect;
use ruvi_tui::ui::{Block, KeyHint};

use crate::config::PickerLayout;

/// Columns of the palette: three fifths of the screen, within these.
const PALETTE_COLS: (u16, u16) = (64, 100);
/// The screen's rows above the palette are one in this many.
const TOP_SHARE: u16 = 10;
/// The palette never ends lower than these fifths of the screen.
const BOTTOM_FIFTHS: u16 = 4;

/// The smallest screen with the text beside the list, in columns and rows.
const SIDE_MIN: (u16, u16) = (90, 16);
/// Tenths of the screen's columns that box takes, and the most it takes.
const SIDE_COLS: (u16, u16) = (9, 180);
/// Rows left under that box.
const SIDE_BELOW: u16 = 3;
/// Fifths of that box's columns the list takes.
const LIST_FIFTHS: u16 = 2;
/// Blank columns between the list and the text.
const SIDE_GAP: u16 = 3;

/// The smallest screen with the text under the list, in columns and rows.
const STACKED_MIN: (u16, u16) = (50, 20);
/// Tenths of the screen's columns that box takes, and its bounds.
const STACKED_COLS: (u16, u16, u16) = (7, 64, 120);
/// Rows left over and under that box: under it are the statusline and the
/// command line.
const STACKED_AROUND: (u16, u16) = (1, 2);

/// The parts of a search.
pub(super) struct Places<'a> {
    /// The box with everything in it.
    pub(super) area: Rect,
    pub(super) block: Block<'a>,
    pub(super) field: Rect,
    /// The rows of the list itself.
    pub(super) list: Rect,
    /// The columns the selected row fills.
    pub(super) row: Rect,
    /// Whether a row under the list says which part of it is shown.
    pub(super) more: bool,
    pub(super) preview: Option<Rect>,
}

/// The parts of a list of `len` entries on a screen of `size` columns and rows:
/// as `layout` says, or the next smaller one where there is no room for it.
pub(super) fn places<'a>(
    layout: PickerLayout,
    size: (u16, u16),
    len: usize,
    (title, keys): (&'a str, &'a [KeyHint<'a>]),
) -> Places<'a> {
    let fits = |min: (u16, u16)| size.0 >= min.0 && size.1 >= min.1;
    let block = Block {
        title,
        keys,
        airy: true,
        ..Block::default()
    };
    match layout {
        PickerLayout::Side if fits(SIDE_MIN) => side(size, block),
        PickerLayout::Side | PickerLayout::Stacked if fits(STACKED_MIN) => stacked(size, block),
        _ => palette(size, len, Block { title: "", ..block }),
    }
}

/// The list at the left and the text at the right, from the title down.
fn side((cols, rows): (u16, u16), block: Block<'_>) -> Places<'_> {
    let width = (cols / 10 * SIDE_COLS.0).min(SIDE_COLS.1);
    let top = rows / TOP_SHARE;
    let area = Rect {
        row: top,
        col: (cols - width) / 2,
        width,
        height: rows - top - SIDE_BELOW,
    };
    let inner = block.content(area);
    let list_cols = inner.width / 5 * LIST_FIFTHS;
    let text_at = list_cols + SIDE_GAP;
    // The first row of the box is empty, and the title is on the second.
    let text_top = area.row + 1;
    let (field, list) = under_field(Rect {
        width: list_cols,
        ..inner
    });
    Places {
        area,
        block,
        field,
        list,
        row: Rect {
            width: list.col + list_cols + 1 - area.col,
            ..area
        },
        more: false,
        preview: Some(Rect {
            row: text_top,
            col: inner.col + text_at,
            width: inner.width - text_at,
            height: inner.row + inner.height - text_top,
        }),
    }
}

/// The list over the text, each with half of the rows.
fn stacked((cols, rows): (u16, u16), block: Block<'_>) -> Places<'_> {
    let (tenths, least, most) = STACKED_COLS;
    let width = (cols / 10 * tenths).clamp(least, most).min(cols);
    let (above, below) = STACKED_AROUND;
    let area = Rect {
        row: above,
        col: (cols - width) / 2,
        width,
        height: rows - above - below,
    };
    let (field, rest) = under_field(block.content(area));
    let list = Rect {
        height: rest.height.saturating_sub(1) / 2,
        ..rest
    };
    let text_at = list.height + 1;
    Places {
        area,
        block,
        field,
        list,
        row: area,
        more: false,
        preview: Some(Rect {
            row: rest.row + text_at,
            height: rest.height.saturating_sub(text_at),
            ..rest
        }),
    }
}

/// The search field in the first row of `inner`, and what is left under it and
/// an empty row.
const fn under_field(inner: Rect) -> (Rect, Rect) {
    let field = Rect { height: 1, ..inner };
    let rest = Rect {
        row: inner.row + 2,
        height: inner.height.saturating_sub(2),
        ..inner
    };
    (field, rest)
}

/// The palette for a list of `len` entries.
fn palette((cols, rows): (u16, u16), len: usize, mut block: Block<'_>) -> Places<'_> {
    let width = (cols / 5 * 3)
        .clamp(PALETTE_COLS.0, PALETTE_COLS.1)
        .min(cols);
    let top = rows / TOP_SHARE;
    let most = (rows / 5 * BOTTOM_FIFTHS).saturating_sub(top);
    // An empty list still has a row, for why it is empty.
    let wanted = len.max(1);
    // On a small screen the empty rows go first, then the keys.
    let gap = |block: &Block| usize::from(block.airy);
    let around = |block: &Block| usize::from(block.size(0, 0).1) + 1 + gap(block);
    if usize::from(most) <= around(&block) {
        block.airy = false;
    }
    let room = if usize::from(most) <= around(&block) {
        block.keys = &[];
        usize::from(rows - top)
            .saturating_sub(around(&block))
            .max(1)
    } else {
        usize::from(most) - around(&block)
    };
    let more = wanted > room && room > 1;
    let list_rows = wanted.min(room - usize::from(more));
    let content = 1 + gap(&block) + list_rows + usize::from(more);
    let height = block.size(0, content).1.min(rows - top);
    let area = Rect {
        row: top,
        col: (cols - width) / 2,
        width,
        height,
    };
    let inner = block.content(area);
    let list_at = 1 + u16::from(block.airy);
    let left = inner.height.saturating_sub(list_at);
    Places {
        area,
        block,
        field: Rect { height: 1, ..inner },
        list: Rect {
            row: inner.row + list_at,
            height: u16::try_from(list_rows).unwrap_or(left).min(left),
            ..inner
        },
        row: area,
        more,
        preview: None,
    }
}

#[cfg(test)]
#[path = "picker_layout_tests.rs"]
mod tests;
