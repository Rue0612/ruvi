//! Where the parts of the `:packages` window go, and how text is made to fit.

use ruvi_core::layout::Rect;
use ruvi_tui::ui::Block;

use super::super::file_tree::display_width;

/// Columns of the box before and after its content (the shared block).
const BOX_COLS: u16 = 4;
/// Blank columns between the list and the details.
const GAP: u16 = 2;
/// Width of the details beside the list: wanted, and the least worth showing.
const DETAILS_WIDTH: u16 = 48;
const DETAILS_MIN_WIDTH: u16 = 32;
/// Rows of the box that are neither the list nor the keys: the margins, the
/// title, the blank line under it and the one over the keys.
const CHROME_ROWS: u16 = 5;
/// Least rows the list and the details under it keep when stacked.
const STACKED_LIST_ROWS: u16 = 4;
const STACKED_DETAILS_ROWS: u16 = 6;
/// Columns and rows below which only a banner is drawn.
pub(super) const MIN_COLS: u16 = 20;
pub(super) const MIN_ROWS: u16 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    SideBySide,
    Stacked,
    FullDetails,
    ListOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) window: Rect,
    pub(super) list: Rect,
    pub(super) details: Option<Rect>,
    /// First row of the keys or message at the bottom.
    pub(super) footer_row: u16,
    pub(super) mode: Mode,
    /// Whether the viewport has room for side-by-side or stacked split.
    pub(super) can_split: bool,
}

/// What the window holds, in cells.
#[derive(Clone, Copy, Debug)]
pub(super) struct Content {
    pub(super) list_width: u16,
    pub(super) list_rows: u16,
    /// Rows the details take; `None` while they are hidden.
    pub(super) details_rows: Option<u16>,
    /// `true` when full-pane details mode is active on a small viewport.
    pub(super) details_full: bool,
    pub(super) footer_rows: u16,
}

/// Columns inside the window for the list alone.
pub(super) fn inner_width(cols: u16, list_width: u16) -> u16 {
    list_width.min(cols.saturating_sub(BOX_COLS))
}

/// The width of the details beside a list, when there is room for them.
pub(super) fn side_width(cols: u16, list_width: u16) -> Option<u16> {
    let room = cols.saturating_sub(BOX_COLS + GAP + list_width);
    (room >= DETAILS_MIN_WIDTH).then(|| room.min(DETAILS_WIDTH))
}

pub(super) fn layout(cols: u16, rows: u16, content: Content) -> Layout {
    let list_width = inner_width(cols, content.list_width);
    let side_room = side_width(cols, list_width);
    let chrome = CHROME_ROWS + content.footer_rows;
    let room = rows.saturating_sub(chrome).max(1);
    let can_below = side_room.is_none() && room > STACKED_LIST_ROWS + STACKED_DETAILS_ROWS;
    let can_split = side_room.is_some() || can_below;

    let side = content.details_rows.and(side_room);
    let below = content.details_rows.filter(|_| can_below);
    let full = content
        .details_rows
        .filter(|_| !can_split && content.details_full);

    let body = match (side, below, full) {
        (Some(_), _, _) => content.list_rows.max(content.details_rows.unwrap_or(0)),
        (None, Some(details), _) => content.list_rows.saturating_add(details).saturating_add(1),
        (None, None, Some(details)) => details,
        (None, None, None) => content.list_rows,
    }
    .clamp(1, room);
    let width = (BOX_COLS + list_width + side.map_or(0, |w| GAP + w)).min(cols);
    let height = body.saturating_add(chrome).min(rows);
    let window = Rect {
        row: rows.saturating_sub(height) / 2,
        col: cols.saturating_sub(width) / 2,
        width,
        height,
    };
    let inner = block().content(window);
    let list = Rect {
        height: body,
        width: list_width,
        ..inner
    };
    let (list, details, mode) = if let Some(details_width) = side {
        let details = Rect {
            col: inner.col + list_width + GAP,
            width: details_width,
            ..list
        };
        (list, Some(details), Mode::SideBySide)
    } else if let Some(wanted) = below {
        let height = content
            .list_rows
            .min(body.saturating_sub(STACKED_DETAILS_ROWS + 1))
            .max(STACKED_LIST_ROWS)
            .min(body);
        let details = Rect {
            row: inner.row + height + 1,
            height: wanted.min(body.saturating_sub(height + 1)),
            ..list
        };
        (Rect { height, ..list }, Some(details), Mode::Stacked)
    } else if full.is_some() {
        (list, Some(list), Mode::FullDetails)
    } else {
        (list, None, Mode::ListOnly)
    };
    Layout {
        window,
        list,
        details,
        footer_row: inner.row + body + 1,
        mode,
        can_split,
    }
}

/// The shared box around the screen.
pub(super) const fn block() -> Block<'static> {
    Block {
        role: None,
        title: "Packages",
        beside: "",
        keys: &[],
        airy: true,
    }
}

/// `text` cut into lines of at most `width` columns, at spaces where possible.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let gap = usize::from(!line.is_empty());
        if !line.is_empty() && display_width(&line) + gap + display_width(word) > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        for c in word.chars() {
            let mut next = line.clone();
            next.push(c);
            if display_width(&next) > width {
                lines.push(std::mem::take(&mut line));
            }
            line.push(c);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}
