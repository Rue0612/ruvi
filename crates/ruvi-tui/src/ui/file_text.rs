//! The text of a file that isn't open, such as the preview beside a list: its
//! line numbers and its lines, colored, each cut at the edge.

use ropey::{Rope, RopeSlice};
use ruvi_core::file_lines::line_count;
use ruvi_core::highlight::HighlightGroup;
use ruvi_core::layout::Rect;
use unicode_segmentation::UnicodeSegmentation;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::overlays::{ELLIPSIS, Span, put_spans};
use crate::ui::render::UiTheme;
use crate::ui::shown_text::{cells, shown_cells};

/// Blank columns at each side of the text and its numbers.
const PAD: u16 = 1;
/// Fewest columns of a line number.
const MIN_NUMBER_COLS: usize = 2;
/// Blank columns between a line's number and its text.
const NUMBER_GAP: usize = 2;
/// Characters looked at for each column of a line. One column can hold several
/// that join, but a line of a million of them must not hold up the screen.
pub(super) const CHARS_PER_COL: usize = 4;

/// What [`draw_file_text`] shows.
#[derive(Clone, Copy, Debug)]
pub struct FileText<'a> {
    pub text: &'a Rope,
    /// The colored parts, as bytes of the text, in order.
    pub colors: &'a [(usize, usize, HighlightGroup)],
    /// The first line shown.
    pub top: usize,
    /// The line to set apart, such as the one a search found.
    pub marked: Option<usize>,
    pub tabstop: usize,
}

/// Fills `area` with the background a preview has.
pub fn fill_file_text(grid: &mut CellGrid, area: Rect, theme: &UiTheme) {
    for row in area.row..area.row.saturating_add(area.height) {
        fill_row(grid, row, area, theme.float_bg, theme);
    }
}

/// Fills `area` and says in it why there is no text.
pub fn draw_no_file_text(grid: &mut CellGrid, area: Rect, why: &str, theme: &UiTheme) {
    fill_file_text(grid, area, theme);
    if area.height > 0 {
        let muted = theme.muted_on(theme.float_bg);
        let why: Span = (why.to_owned(), muted, CellModifiers::NONE);
        let room = usize::from(area.width.saturating_sub(2 * PAD));
        put_spans(grid, area.row, area.col + PAD, &[why], room, theme.float_bg);
    }
}

/// Draws the lines of `file` from its top one over `area`.
pub fn draw_file_text(grid: &mut CellGrid, area: Rect, file: &FileText<'_>, theme: &UiTheme) {
    fill_file_text(grid, area, theme);
    let lines = line_count(file.text);
    let number_cols = lines.to_string().len().max(MIN_NUMBER_COLS);
    let gutter = number_cols + NUMBER_GAP;
    let room = usize::from(area.width.saturating_sub(2 * PAD));
    let rows = usize::from(area.height);
    for (row, line) in (area.row..).zip((file.top..lines).take(rows)) {
        let marked = file.marked == Some(line);
        let (number_fg, bg) = if marked {
            (theme.gutter_active_fg, theme.cursorline_bg)
        } else {
            (
                theme.readable(theme.gutter_fg, theme.float_bg),
                theme.float_bg,
            )
        };
        if marked {
            fill_row(grid, row, area, bg, theme);
        }
        let number = format!("{:>number_cols$}", line + 1);
        let number = [(number, number_fg, CellModifiers::NONE)];
        put_spans(grid, row, area.col + PAD, &number, room, bg);
        if let Some(room) = room.checked_sub(gutter + 1) {
            let col = area.col + PAD + u16::try_from(gutter).unwrap_or(0);
            draw_line(grid, (row, col), (file, line), room + 1, bg, theme);
        }
    }
}

fn fill_row(grid: &mut CellGrid, row: u16, area: Rect, bg: Color, theme: &UiTheme) {
    for col in area.col..area.col.saturating_add(area.width) {
        grid.set_cell_with_char(row, col, ' ', theme.fg, bg, None, CellModifiers::NONE);
    }
}

/// The start of `line` that can matter for `room` columns, without its end,
/// and whether that is all of it.
fn head_of(line: RopeSlice<'_>, room: usize) -> (String, bool) {
    let most = (room + 1).saturating_mul(CHARS_PER_COL);
    let whole = line.len_chars() <= most;
    let mut head: String = line.chars().take(most).collect();
    if whole {
        let len = head.trim_end_matches(['\n', '\r']).len();
        head.truncate(len);
    }
    (head, whole)
}

/// What goes in one cell of a line, or in two.
pub(super) struct Piece {
    /// Where its text starts, counted as the colors are.
    pub(super) byte: usize,
    /// Columns before it.
    at: usize,
    text: String,
    width: usize,
    /// Text and background.
    pub(super) colors: (Color, Color),
    pub(super) modifiers: CellModifiers,
}

/// A line cut into the cells it takes.
pub(super) struct Line {
    pub(super) pieces: Vec<Piece>,
    /// Whether it goes on after the last column.
    cut: bool,
}

fn draw_line(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    (file, line): (&FileText<'_>, usize),
    room: usize,
    bg: Color,
    theme: &UiTheme,
) {
    let start = file.text.line_to_byte(line);
    let head = head_of(file.text.line(line), room);
    let look = (file.colors, file.tabstop);
    let line = line_pieces((&head.0, head.1), start, look, room, bg, theme);
    put_line(grid, (row, col), line, room, bg, theme);
}

/// The colored cells of `head`, the start of a line or all of it (`whole`),
/// that fit in `room` columns. `start` is where it is in what `colors` count.
pub(super) fn line_pieces(
    (head, whole): (&str, bool),
    start: usize,
    (colors, tabstop): (&[(usize, usize, HighlightGroup)], usize),
    room: usize,
    bg: Color,
    theme: &UiTheme,
) -> Line {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut used = 0;
    let mut color = colors.partition_point(|span| span.1 <= start);
    'line: for (at, grapheme) in head.grapheme_indices(true) {
        if grapheme == "\t" {
            let stop = tabstop.max(1);
            used += stop - used % stop;
        } else {
            let byte = start + at;
            while colors.get(color).is_some_and(|span| span.1 <= byte) {
                color += 1;
            }
            let group = colors.get(color).filter(|span| span.0 <= byte);
            let style = group.and_then(|span| theme.syntax.get(span.2));
            let fg = style.and_then(|style| style.fg).unwrap_or(theme.fg);
            let modifiers = style.map_or(CellModifiers::NONE, |style| style.modifiers);
            let (shown, colors) = shown_cells(grapheme, (fg, bg), theme);
            for (_, piece, width) in cells(&shown) {
                pieces.push(Piece {
                    byte,
                    at: used,
                    text: piece.to_owned(),
                    width,
                    colors,
                    modifiers,
                });
                used += width;
                if used > room {
                    break 'line;
                }
            }
        }
        if used > room {
            break;
        }
    }
    Line {
        pieces,
        cut: used > room || !whole,
    }
}

/// Draws `line` from `col` on, with an ellipsis where it is cut.
pub(super) fn put_line(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    line: Line,
    room: usize,
    bg: Color,
    theme: &UiTheme,
) {
    let Line { pieces, cut } = line;
    let limit = if cut { room.saturating_sub(1) } else { room };
    let column = |at: usize| col.saturating_add(u16::try_from(at).unwrap_or(u16::MAX));
    let mut end = 0;
    for piece in pieces {
        let (at, width, modifiers) = (piece.at, piece.width, piece.modifiers);
        let (fg, bg) = piece.colors;
        if width == 0 || at + width > limit {
            continue;
        }
        grid.set_cell(row, column(at), &piece.text, fg, bg, None, modifiers);
        if width == 2 {
            grid.set_continuation(row, column(at + 1), fg, bg, None, modifiers);
        }
        end = at + width;
    }
    if cut {
        let muted = theme.muted_on(bg);
        let at = column(end.min(limit));
        grid.set_cell(row, at, ELLIPSIS, muted, bg, None, CellModifiers::NONE);
    }
}

#[cfg(test)]
#[path = "file_text_tests.rs"]
mod tests;
