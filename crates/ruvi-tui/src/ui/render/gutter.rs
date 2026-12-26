//! The right part of the gutter, like snacks.nvim's statuscolumn: the fold
//! marker, else the Git sign.

use ruvi_core::coords::BufferRow;
use ruvi_core::git_signs::GitSign;

use super::{CellGrid, CellModifiers, Color, PaneView, UiTheme};

/// Where one line's gutter is drawn.
pub(super) struct RightColumn {
    pub row: BufferRow,
    pub screen_row: u16,
    pub col_start: u16,
    pub bg: Color,
}

const fn git_fg(sign: GitSign, theme: &UiTheme) -> Color {
    match sign {
        GitSign::Add | GitSign::Untracked => theme.git.add_fg,
        GitSign::Change | GitSign::ChangeDelete => theme.git.change_fg,
        GitSign::Delete | GitSign::TopDelete => theme.git.delete_fg,
    }
}

/// Draws the first screen row of a line's right column. `widths` are those of
/// the sign column, the line number and the fold column. Without a fold
/// column the Git sign takes the second cell of the sign column.
pub(super) fn draw_right_column(
    grid: &mut CellGrid,
    pane: &PaneView<'_>,
    theme: &UiTheme,
    at: &RightColumn,
    widths: (u16, u16, u16),
) {
    let (sign_cols, num_cols, fold_cols) = widths;
    let git = pane.git_signs.and_then(|m| m.get(&at.row)).copied();
    let git = git.map(|sign| (sign.glyph(), git_fg(sign, theme)));
    if fold_cols == 0 {
        if let Some((ch, fg)) = git.filter(|_| sign_cols > 1) {
            put(grid, at, at.col_start + 1, ch, fg);
        }
        return;
    }
    let start = at.col_start + sign_cols + num_cols;
    let marker = pane
        .fold_markers
        .and_then(|m| m.get(&at.row))
        .map(|&closed| if closed { '\u{25b8}' } else { '\u{25be}' });
    let (first, fg) = match (marker, git) {
        (Some(marker), _) => (marker, theme.foldcolumn_fg),
        (None, Some(git)) => git,
        (None, None) => (' ', theme.foldcolumn_fg),
    };
    put(grid, at, start, first, fg);
    for col in (start + 1)..(start + fold_cols) {
        put(grid, at, col, ' ', theme.foldcolumn_fg);
    }
}

fn put(grid: &mut CellGrid, at: &RightColumn, col: u16, ch: char, fg: Color) {
    grid.set_cell_with_char(at.screen_row, col, ch, fg, at.bg, None, CellModifiers::NONE);
}
