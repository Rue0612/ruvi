//! Where the parts of the `:packages` window go, and how text is made to fit.

use super::super::file_tree::display_width;

/// The thin bar at the left of the window and the blank columns beside it.
pub(super) const BAR: u16 = 1;
pub(super) const PAD: u16 = 2;
/// Blank columns between the list and the details.
const GAP: u16 = 2;
/// Width of the details beside the list: wanted, and the least worth showing.
const DETAILS_WIDTH: u16 = 48;
const DETAILS_MIN_WIDTH: u16 = 32;
/// Rows of the window that are not the list: the margins, the title, the
/// blank lines around the list and one line of keys.
const CHROME_ROWS: u16 = 6;
/// Least rows the list and the details under it keep when stacked.
const STACKED_LIST_ROWS: u16 = 4;
const STACKED_DETAILS_ROWS: u16 = 6;
/// Columns and rows below which only a banner is drawn.
pub(super) const MIN_COLS: u16 = 20;
pub(super) const MIN_ROWS: u16 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Rect {
    pub(super) top: u16,
    pub(super) left: u16,
    pub(super) width: u16,
    pub(super) height: u16,
}

impl Rect {
    pub(super) const fn contains(self, row: u16, col: u16) -> bool {
        row >= self.top
            && row - self.top < self.height
            && col >= self.left
            && col - self.left < self.width
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) window: Rect,
    pub(super) title_row: u16,
    pub(super) list: Rect,
    pub(super) details: Option<Rect>,
    /// First row of the keys or message at the bottom.
    pub(super) footer_row: u16,
}

/// What the window holds, in cells.
#[derive(Clone, Copy, Debug)]
pub(super) struct Content {
    pub(super) list_width: u16,
    pub(super) list_rows: u16,
    /// Rows the details take; `None` while they are hidden.
    pub(super) details_rows: Option<u16>,
    pub(super) footer_rows: u16,
}

/// Columns inside the window for the list alone.
pub(super) fn inner_width(cols: u16, list_width: u16) -> u16 {
    list_width.min(cols.saturating_sub(BAR + 2 * PAD))
}

/// The width of the details beside a list, when there is room for them.
pub(super) fn side_width(cols: u16, list_width: u16) -> Option<u16> {
    let room = cols.saturating_sub(BAR + 2 * PAD + GAP + list_width);
    (room >= DETAILS_MIN_WIDTH).then(|| room.min(DETAILS_WIDTH))
}

pub(super) fn layout(cols: u16, rows: u16, content: Content) -> Layout {
    let list_width = inner_width(cols, content.list_width);
    let side = content
        .details_rows
        .and_then(|_| side_width(cols, list_width));
    let chrome = CHROME_ROWS + content.footer_rows.saturating_sub(1);
    let room = rows.saturating_sub(chrome).max(1);
    let below = content
        .details_rows
        .filter(|_| side.is_none() && room >= STACKED_LIST_ROWS + STACKED_DETAILS_ROWS + 1);

    let body = match (side, below) {
        (Some(_), _) => content.list_rows.max(content.details_rows.unwrap_or(0)),
        (None, Some(details)) => content.list_rows.saturating_add(details).saturating_add(1),
        (None, None) => content.list_rows,
    }
    .clamp(1, room);
    let width = BAR + 2 * PAD + list_width + side.map_or(0, |w| GAP + w);
    let width = width.min(cols);
    let height = body.saturating_add(chrome).min(rows);
    let window = Rect {
        top: rows.saturating_sub(height) / 2,
        left: cols.saturating_sub(width) / 2,
        width,
        height,
    };
    let list_top = window.top + 3;
    let left = window.left + BAR + PAD;
    let (list_height, details) = if let Some(details_width) = side {
        let rect = Rect {
            top: window.top + 1,
            left: left + list_width + GAP,
            width: details_width,
            height: body + 2,
        };
        (body, Some(rect))
    } else if let Some(wanted) = below {
        let list = content
            .list_rows
            .min(body.saturating_sub(STACKED_DETAILS_ROWS + 1))
            .max(STACKED_LIST_ROWS)
            .min(body);
        let rect = Rect {
            top: list_top + list + 1,
            left,
            width: list_width,
            height: wanted.min(body.saturating_sub(list + 1)),
        };
        (list, Some(rect))
    } else {
        (body, None)
    };
    Layout {
        window,
        title_row: window.top + 1,
        list: Rect {
            top: list_top,
            left,
            width: list_width,
            height: list_height,
        },
        details,
        footer_row: list_top + body + 1,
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
