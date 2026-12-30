//! What the gutter and the line show of Git, and the right part of the
//! gutter as in snacks.nvim's statuscolumn: the fold marker, else the sign.

use std::ops::Range;

use ruvi_core::coords::BufferRow;
use ruvi_core::git_signs::{GitCell, GitSign};

use super::diagnostic_draw::{diagnostic_fg, diagnostic_sign};
use super::{CellGrid, CellModifiers, Color, PaneView, UiTheme};

/// The sign of the line where the debugged program stopped.
const STOPPED_SIGN: char = '\u{25b6}';

/// Where one line's gutter is drawn.
pub(super) struct RightColumn {
    pub row: BufferRow,
    /// A wrapped line's later screen row, which has no marker or sign.
    pub continuation: bool,
    pub screen_row: u16,
    pub col_start: u16,
    pub bg: Color,
}

/// Whether the debugged program stopped at `row`.
pub(super) fn stops_at(pane: &PaneView<'_>, row: BufferRow) -> bool {
    pane.stop.is_some_and(|stop| stop.row == Some(row))
}

/// The color of the sign and the number of that line.
fn stop_fg(pane: &PaneView<'_>, theme: &UiTheme) -> Color {
    if pane.stop.is_some_and(|stop| stop.failed) {
        theme.diagnostic_error_fg
    } else {
        theme.debug.stopped_fg
    }
}

/// The signs of `row`, the first ones in the first cells: the program stopped
/// there, else its breakpoint; its worst diagnostic and its mark.
pub(super) fn row_signs(
    pane: &PaneView<'_>,
    row: BufferRow,
    theme: &UiTheme,
) -> [Option<(char, Color)>; 3] {
    let breakpoint = pane.breakpoints.and_then(|m| m.get(&row));
    let diagnostic = pane.diagnostics.and_then(|m| m.get(&row)?.sign);
    let mark = pane.mark_signs.and_then(|m| m.get(&row));
    let stopped = stops_at(pane, row).then_some((STOPPED_SIGN, stop_fg(pane, theme)));
    [
        stopped.or_else(|| {
            breakpoint.map(|&kind| (kind.sign(), theme.debug.sign_fg(kind, theme.gutter_fg)))
        }),
        diagnostic.map(|severity| {
            (
                diagnostic_sign(severity, theme),
                diagnostic_fg(severity, theme),
            )
        }),
        mark.map(|&name| (name, theme.mark_sign_fg)),
    ]
}

const fn git_fg(sign: GitSign, theme: &UiTheme) -> Color {
    match sign {
        GitSign::Add | GitSign::Untracked => theme.git.added,
        GitSign::Change | GitSign::ChangeDelete => theme.git.changed,
        GitSign::Delete | GitSign::TopDelete => theme.git.deleted,
    }
}

fn cell(pane: &PaneView<'_>, row: BufferRow) -> Option<GitCell> {
    pane.git_signs.and_then(|m| m.get(&row)).copied()
}

/// The color of a line number: Git's when it colors the line's.
pub(super) fn number_fg(pane: &PaneView<'_>, row: BufferRow, theme: &UiTheme) -> Color {
    if stops_at(pane, row) {
        return stop_fg(pane, theme);
    }
    match cell(pane, row).filter(|c| c.number) {
        Some(cell) => git_fg(cell.sign, theme),
        None if row == pane.cursor.0 => theme.gutter_active_fg,
        None => theme.gutter_fg,
    }
}

/// The line's background when Git colors it: the colors of a diff. Deleted
/// lines have none, as the line that carries their sign didn't change.
pub(super) fn git_line_bg(pane: &PaneView<'_>, row: BufferRow, theme: &UiTheme) -> Option<Color> {
    match cell(pane, row).filter(|c| c.line)?.sign {
        GitSign::Add | GitSign::Untracked => Some(theme.diff.add_bg),
        GitSign::Change | GitSign::ChangeDelete => Some(theme.diff.change_bg),
        GitSign::Delete | GitSign::TopDelete => None,
    }
}

/// The background of a line's gutter: Git's when it colors it, in which case
/// the gutter's `cells` of `screen_row` are filled with it, else `row_bg`.
pub(super) fn gutter_bg(
    grid: &mut CellGrid,
    pane: &PaneView<'_>,
    theme: &UiTheme,
    (row, screen_row): (BufferRow, u16),
    cells: Range<u16>,
    row_bg: Color,
) -> Color {
    let Some(cell) = cell(pane, row).filter(|c| c.backline) else {
        return row_bg;
    };
    let bg = match cell.sign {
        GitSign::Add | GitSign::Untracked => theme.diff.add_bg,
        GitSign::Change | GitSign::ChangeDelete => theme.diff.change_bg,
        GitSign::Delete | GitSign::TopDelete => theme.diff.delete_bg,
    };
    for col in cells {
        let fg = theme.gutter_fg;
        grid.set_cell_with_char(screen_row, col, ' ', fg, bg, None, CellModifiers::NONE);
    }
    bg
}

/// Draws a screen row of a line's right column. `widths` are those of
/// the sign column, the line number and the fold column. When a fold
/// marker and a Git sign share a row, both are shown if `fold_cols >= 2`;
/// otherwise the Git sign falls back to the first blank gutter cell.
pub(super) fn draw_right_column(
    grid: &mut CellGrid,
    pane: &PaneView<'_>,
    theme: &UiTheme,
    at: &RightColumn,
    widths: (u16, u16, u16),
) {
    let (sign_cols, num_cols, fold_cols) = widths;
    if at.continuation {
        let start = at.col_start + sign_cols + num_cols;
        for col in start..(start + fold_cols) {
            put(grid, at, col, ' ', theme.foldcolumn_fg);
        }
        return;
    }
    let git = cell(pane, at.row).and_then(|c| Some((c.glyph?, git_fg(c.sign, theme))));
    if fold_cols == 0 {
        if let Some((ch, fg)) = git
            && let Some(col) = fallback_git_col(grid, at, sign_cols, num_cols)
        {
            put(grid, at, col, ch, fg);
        }
        return;
    }
    let start = at.col_start + sign_cols + num_cols;
    let marker = pane
        .fold_markers
        .and_then(|m| m.get(&at.row))
        .map(|&closed| if closed { '\u{25b8}' } else { '\u{25be}' });
    for col in start..(start + fold_cols) {
        put(grid, at, col, ' ', theme.foldcolumn_fg);
    }
    match (marker, git) {
        (Some(marker), Some((ch, fg))) => {
            put(grid, at, start, marker, theme.foldcolumn_fg);
            if fold_cols >= 2 {
                put(grid, at, start + 1, ch, fg);
            } else if let Some(col) = fallback_git_col(grid, at, sign_cols, num_cols) {
                put(grid, at, col, ch, fg);
            }
        }
        (Some(marker), None) => {
            put(grid, at, start, marker, theme.foldcolumn_fg);
        }
        (None, Some((ch, fg))) => {
            put(grid, at, start, ch, fg);
        }
        (None, None) => {}
    }
}

fn fallback_git_col(
    grid: &CellGrid,
    at: &RightColumn,
    sign_cols: u16,
    num_cols: u16,
) -> Option<u16> {
    let candidates = [
        (sign_cols > 1).then(|| at.col_start + 1),
        (sign_cols > 0).then_some(at.col_start),
        (num_cols > 0).then(|| at.col_start + sign_cols + num_cols - 1),
    ];
    candidates
        .into_iter()
        .flatten()
        .find(|&col| is_blank(grid, at.screen_row, col))
}

fn is_blank(grid: &CellGrid, row: u16, col: u16) -> bool {
    grid.get(row, col)
        .is_some_and(|cell| grid.resolve_grapheme(&cell.grapheme) == " ")
}

fn put(grid: &mut CellGrid, at: &RightColumn, col: u16, ch: char, fg: Color) {
    grid.set_cell_with_char(at.screen_row, col, ch, fg, at.bg, None, CellModifiers::NONE);
}
