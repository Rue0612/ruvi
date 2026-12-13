//! Scroll math for any list UI (the file picker, the file tree, and later
//! dialogs and other frontends): it knows nothing about drawing, so every
//! frontend scrolls its lists the same way.
//!
//! Lists follow the editor's `scrolloff` (`:help scrolloff`) like Neovim does:
//! while the list can still scroll, the selected row stays at least `scrolloff`
//! rows away from the top and bottom edges, so moving down a long list never
//! leaves the selection on the last visible row.

use crate::editor::{EditorState, WindowOptions};

/// `scrolloff` a list uses before it has seen the editor: the option's default.
#[must_use]
pub fn default_scrolloff() -> usize {
    usize::from(WindowOptions::default().scrolloff)
}

/// `scrolloff` of the window the user is in, which the list UIs follow too.
#[must_use]
pub fn editor_scrolloff(editor: &EditorState) -> usize {
    usize::from(editor.active_window().options.scrolloff)
}

/// First visible item of a list that shows `rows` of `total` items.
///
/// `stored` is the previous first item: the view only moves when `selected`
/// comes closer than `scrolloff` rows to an edge, so it stays put while the
/// selection moves inside the window. The margin is clamped to half the window,
/// as in the editor, so short windows still scroll one row at a time.
#[must_use]
pub fn list_scroll(
    stored: usize,
    selected: usize,
    total: usize,
    rows: usize,
    scrolloff: usize,
) -> usize {
    if rows == 0 || total <= rows {
        return 0;
    }
    let max_scroll = total - rows;
    let margin = scrolloff.min((rows - 1) / 2);
    let mut scroll = stored.min(max_scroll);
    if selected < scroll + margin {
        scroll = selected.saturating_sub(margin);
    } else if selected + margin >= scroll + rows {
        scroll = selected + margin + 1 - rows;
    }
    scroll.min(max_scroll)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rue's `scrolloff` (nvim-spec/options.md), also the option's default.
    const SO: usize = 10;
    /// Rows a window shows in the math tests; a margin of 10 fits exactly.
    const ROWS: usize = 21;
    const TOTAL: usize = 60;

    #[test]
    fn short_lists_never_scroll() {
        assert_eq!(list_scroll(5, 9, 10, 10, SO), 0);
        assert_eq!(list_scroll(0, 3, 4, 0, SO), 0);
    }

    #[test]
    fn moving_down_keeps_scrolloff_rows_below_the_selection() {
        // Rows 0..21 visible: the selection may reach row 10 before scrolling.
        assert_eq!(list_scroll(0, 10, TOTAL, ROWS, SO), 0);
        assert_eq!(list_scroll(0, 11, TOTAL, ROWS, SO), 1);
        assert_eq!(list_scroll(1, 25, TOTAL, ROWS, SO), 15);
    }

    #[test]
    fn the_view_is_sticky_until_the_selection_nears_the_top() {
        // 29 rows from row 7: the selection moves freely over rows 17..=25.
        assert_eq!(list_scroll(7, 24, TOTAL, 29, SO), 7);
        assert_eq!(list_scroll(7, 17, TOTAL, 29, SO), 7);
        assert_eq!(list_scroll(7, 16, TOTAL, 29, SO), 6);
    }

    #[test]
    fn the_margin_shrinks_at_the_ends_of_the_list() {
        assert_eq!(list_scroll(0, TOTAL - 1, TOTAL, ROWS, SO), TOTAL - ROWS);
        assert_eq!(list_scroll(TOTAL - ROWS, 0, TOTAL, ROWS, SO), 0);
        assert_eq!(list_scroll(99, 50, TOTAL, ROWS, SO), TOTAL - ROWS);
    }

    #[test]
    fn the_margin_is_clamped_to_half_a_short_window() {
        // 5 rows: the margin can be at most 2, so row 2 is the middle.
        assert_eq!(list_scroll(0, 2, TOTAL, 5, SO), 0);
        assert_eq!(list_scroll(0, 3, TOTAL, 5, SO), 1);
        assert_eq!(list_scroll(10, 30, TOTAL, 1, SO), 30);
    }

    #[test]
    fn zero_scrolloff_scrolls_only_at_the_edge() {
        assert_eq!(list_scroll(0, 20, TOTAL, ROWS, 0), 0);
        assert_eq!(list_scroll(0, 21, TOTAL, ROWS, 0), 1);
    }

    #[test]
    fn default_is_the_editor_default() {
        assert_eq!(default_scrolloff(), SO);
        assert_eq!(editor_scrolloff(&EditorState::new()), SO);
    }
}
