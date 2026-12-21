//! Keeping a window's cursor on screen when it moves.

use super::virtual_lines::shown_virtual_lines;
use super::{Buffer, DisplayCol, VisualRow, WindowState, cursor_row_byte_col_for};

/// Scrolls `win` so that its cursor is visible with `scrolloff` rows around
/// it. Virtual lines (decision 0031) take screen rows between buffer lines,
/// so they count when the cursor is near the bottom.
pub(super) fn ensure_cursor_visible_in_window(win: &mut WindowState, buf: &Buffer) {
    let (buf_row, byte_col) = cursor_row_byte_col_for(win.cursor, buf);
    let vis = win
        .display_map
        .buffer_to_visual(buf_row, byte_col, buf.rope());

    let total_vrows = win.display_map.visual_line_count().max(1);
    let view_rows = usize::from(win.viewport.1).max(1);
    let scrolloff = usize::from(win.options.scrolloff).min(view_rows.saturating_sub(1) / 2);

    let mut top = win.top_visual_row.0.min(total_vrows.saturating_sub(1));
    if vis.row.0 < top + scrolloff {
        top = vis.row.0.saturating_sub(scrolloff);
    } else if vis.row.0 >= top + view_rows - scrolloff {
        top = (vis.row.0 + scrolloff + 1).saturating_sub(view_rows);
    }
    while top < vis.row.0 && screen_rows(win, top, vis.row.0) + scrolloff > view_rows {
        top += 1;
    }
    win.top_visual_row = VisualRow(top.min(total_vrows.saturating_sub(1)));

    if win.options.wrap {
        win.left_col = DisplayCol(0);
    } else {
        let view_cols = usize::from(win.viewport.0).max(1);
        let mut left = win.left_col.0;
        if vis.col.0 < left {
            left = vis.col.0;
        } else if vis.col.0 >= left + view_cols {
            left = vis.col.0 + 1 - view_cols;
        }
        win.left_col = DisplayCol(left);
    }
}

/// Screen rows that visual rows `top..=last` take, with the virtual lines
/// drawn above the first visual row of each buffer line among them.
fn screen_rows(win: &WindowState, top: usize, last: usize) -> usize {
    let rows = last - top + 1;
    let Some(lines) = shown_virtual_lines(win) else {
        return rows;
    };
    let extra: usize = (top..=last)
        .filter_map(|vrow| win.display_map.visual_row(VisualRow(vrow)))
        .filter(|entry| !entry.is_continuation)
        .filter_map(|entry| lines.before.get(&entry.buffer_row))
        .map(Vec::len)
        .sum();
    rows + extra
}
