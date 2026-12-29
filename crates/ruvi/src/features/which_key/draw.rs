//! Draws the placed key hints panel.

use ruvi_core::display_map::char_display_width;
use ruvi_core::layout::Rect;
use ruvi_tui::ui::{
    Block, CellGrid, CellModifiers, Color, PluginRole, UiTheme, draw_block, put_keys,
};

use super::entries::Entry;
use super::layout::{COL_SPACING, KEY_GAP, Panel, split};
use super::text_width;

const ELLIPSIS: char = '…';
/// Blank cells between the parts of the title row.
const PART_GAP: usize = 2;
const HELP_GAP: usize = 3;

/// The title row's texts.
pub(super) struct Header<'a> {
    pub(super) keys: &'a str,
    pub(super) title: &'a str,
}

/// How much of the list is shown: `24 keys`, or `13–24 of 24`.
fn count(first: usize, shown: usize, total: usize) -> String {
    if shown >= total {
        format!("{total} keys")
    } else {
        format!("{}–{} of {total}", first + 1, first + shown)
    }
}

/// The keys named on the right of the title row, the scroll key first.
fn help(first: usize, shown: usize, total: usize) -> Vec<(&'static str, &'static str)> {
    let mut help = Vec::new();
    if first + shown < total {
        help.push(("Ctrl-d", "more"));
    } else if first > 0 {
        help.push(("Ctrl-u", "up"));
    }
    help.push(("Bksp", "back"));
    help.push(("Esc", "close"));
    help
}

fn help_width(help: &[(&str, &str)]) -> usize {
    help.iter()
        .map(|(k, d)| text_width(k) + 1 + text_width(d) + HELP_GAP)
        .sum::<usize>()
        .saturating_sub(HELP_GAP)
}

/// Draws `entries[first..]` that fit on `panel`.
pub(super) fn panel(
    grid: &mut CellGrid,
    theme: &UiTheme,
    panel: &Panel,
    header: &Header<'_>,
    entries: &[Entry],
    first: usize,
) {
    let frame = Block {
        airy: panel.padded,
        ..Block::default()
    };
    let area = Rect {
        row: panel.top,
        col: panel.left,
        width: panel.width,
        height: panel.height,
    };
    let inner = draw_block(grid, area, &frame, theme);
    let text = usize::from(inner.col);
    let end = text + usize::from(inner.width);
    let title_row = inner.row;
    let shown = entries.len().saturating_sub(first).min(panel.per_page());
    draw_header(
        grid,
        theme,
        (title_row, text, end),
        header,
        (first, shown, entries.len()),
    );
    let first_key_row = title_row + if panel.padded { 2 } else { 1 };
    let page = &entries[first.min(entries.len())..][..shown];
    let mut x = text;
    // Entries flow down each column, then on to the next.
    for column in split(page, panel.key_rows, end.saturating_sub(text)) {
        let right = (x + column.width).min(end);
        for (entry, y) in column.entries.iter().zip(first_key_row..) {
            draw_entry(grid, theme, (y, x, right), column.key_width, entry);
        }
        x += column.width + COL_SPACING;
    }
}

fn draw_header(
    grid: &mut CellGrid,
    theme: &UiTheme,
    (row, start, end): (u16, usize, usize),
    header: &Header<'_>,
    (first, shown, total): (usize, usize, usize),
) {
    let bg = theme.block_bg();
    let count = count(first, shown, total);
    let mut title = header.title;
    let mut help = help(first, shown, total);
    let width = end.saturating_sub(start);
    let left_width = |title: &str| {
        let title = if title.is_empty() {
            0
        } else {
            text_width(title) + PART_GAP
        };
        text_width(header.keys) + PART_GAP + title + text_width(&count)
    };
    // What goes first when the row is too narrow: `back`, the title, `close`.
    // The count and the scroll key always stay.
    let fits = |title: &str, help: &[(&str, &str)]| {
        left_width(title) + PART_GAP + help_width(help) <= width
    };
    if !fits(title, &help) {
        help.retain(|(_, what)| *what != "back");
    }
    if !fits(title, &help) {
        title = "";
    }
    if !fits(title, &help) {
        help.retain(|(_, what)| *what != "close");
    }
    let bold = CellModifiers::BOLD;
    let mut x = put(
        grid,
        (row, start, end),
        header.keys,
        theme.float_fg,
        bg,
        bold,
    );
    if !title.is_empty() {
        x = put(
            grid,
            (row, x + PART_GAP, end),
            title,
            theme.float_fg,
            bg,
            bold,
        );
    }
    let dim = theme.plugin_fg(PluginRole::Muted);
    put(
        grid,
        (row, x + PART_GAP, end),
        &count,
        dim,
        bg,
        CellModifiers::NONE,
    );
    let at = end.saturating_sub(help_width(&help));
    put_keys(
        grid,
        (row, column(at)),
        &help,
        end.saturating_sub(at),
        theme,
    );
}

fn draw_entry(
    grid: &mut CellGrid,
    theme: &UiTheme,
    (row, x, end): (u16, usize, usize),
    key_width: usize,
    entry: &Entry,
) {
    let bg = theme.block_bg();
    let key_fg = theme.dialog_key_fg;
    put(
        grid,
        (row, x, end),
        &entry.key,
        key_fg,
        bg,
        CellModifiers::BOLD,
    );
    let fg = if entry.group {
        theme.which_key_group_fg
    } else if entry.value {
        theme.which_key_separator_fg
    } else {
        theme.which_key_desc_fg
    };
    let at = x + key_width + KEY_GAP;
    let desc = truncate(&entry.desc, end.saturating_sub(at));
    put(grid, (row, at, end), &desc, fg, bg, CellModifiers::NONE);
}

/// Writes `text` from column `x`, stopping before `end`. Returns the next column.
fn put(
    grid: &mut CellGrid,
    (row, x, end): (u16, usize, usize),
    text: &str,
    fg: Color,
    bg: Color,
    style: CellModifiers,
) -> usize {
    let mut cx = x;
    for ch in text.chars() {
        let w = char_display_width(ch).max(1);
        if cx + w > end {
            break;
        }
        let col = column(cx);
        grid.set_cell_with_char(row, col, ch, fg, bg, None, style);
        if w == 2 {
            grid.set_continuation(row, col + 1, fg, bg, None, style);
        }
        cx += w;
    }
    cx
}

fn column(x: usize) -> u16 {
    u16::try_from(x).unwrap_or(u16::MAX)
}

/// Cuts `text` to `width` cells, ending in `…` when it was longer.
fn truncate(text: &str, width: usize) -> String {
    if text_width(text) <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = char_display_width(ch).max(1);
        if used + w + 1 > width {
            break;
        }
        out.push(ch);
        used += w;
    }
    if width > 0 {
        out.push(ELLIPSIS);
    }
    out
}
