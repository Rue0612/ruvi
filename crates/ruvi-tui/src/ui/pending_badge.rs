//! "N pending" at the right end of the active window's statusline: how many
//! things wait for the user in the plugins' chats. A click on it opens the
//! list.

use crate::ui::{CellGrid, CellModifiers, UiTheme};

fn label(pending: usize) -> String {
    format!(" {pending} pending ")
}

/// Columns the badge takes in a statusline `width` cells wide: none when
/// nothing waits or it does not fit.
#[must_use]
pub fn pending_badge_width(pending: usize, width: u16) -> u16 {
    u16::try_from(label(pending).len())
        .ok()
        .filter(|&w| pending > 0 && w < width)
        .unwrap_or(0)
}

/// Draws the badge at the right end of the statusline from `col_start` to
/// `col_end` on `row`. Returns where the rest of the statusline ends.
pub(crate) fn draw_pending_badge(
    pending: usize,
    grid: &mut CellGrid,
    row: u16,
    (col_start, col_end): (u16, u16),
    theme: &UiTheme,
) -> u16 {
    let width = pending_badge_width(pending, col_end.saturating_sub(col_start));
    let start = col_end - width;
    for (col, c) in (start..col_end).zip(label(pending).chars()) {
        grid.set_cell_with_char(
            row,
            col,
            c,
            theme.statusline_mode_fg,
            theme.statusline_other_bg,
            None,
            CellModifiers::BOLD,
        );
    }
    start
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_at_the_right_end_and_shortens_the_rest() {
        let mut grid = CellGrid::new(30, 1);
        let end = draw_pending_badge(2, &mut grid, 0, (0, 30), &UiTheme::default());
        assert_eq!(end, 19);
        assert_eq!(&grid.row_text(0)[19..], " 2 pending");
    }

    #[test]
    fn nothing_waiting_or_no_room_draws_nothing() {
        assert_eq!(pending_badge_width(0, 30), 0);
        assert_eq!(pending_badge_width(2, 11), 0);
        assert_eq!(pending_badge_width(12, 30), 12);
    }
}
