//! Keeping a window's cursor on screen when it moves.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::folds::{BufferEdits, fold_text, live_closed_folds};
use super::virtual_lines::shown_virtual_lines;
use super::{Buffer, BufferRow, DisplayCol, VisualRow, WindowState, cursor_row_byte_col_for};

pub(super) fn rebuild_window_display_map(win: &mut WindowState, buf: &Buffer) {
    rebuild_window_display_map_with_edits(win, buf, None);
}

pub(super) fn rebuild_window_display_map_with_edits(
    win: &mut WindowState,
    buf: &Buffer,
    edits: Option<BufferEdits<'_>>,
) {
    if win.holds_layout(edits) {
        return;
    }
    let same_buffer = win.cached_buffer_id == win.buffer_id;
    if !same_buffer && !win.closed_folds.is_empty() {
        // Folds belong to the buffer the window showed before.
        win.closed_folds.clear();
        win.fold_version += 1;
    }
    let params = (
        win.viewport.0,
        win.options.wrap,
        win.options.breakindent,
        win.options.tabstop,
        win.fold_version,
        buf.inlays().generation(),
    );
    if same_buffer && win.cached_version == buf.version() && win.cached_params == params {
        return;
    }

    let folds = live_closed_folds(win, buf)
        .iter()
        .map(|&(start, end)| crate::display_map::FoldRegion {
            start_row: BufferRow(start),
            end_row: BufferRow(end),
            text: fold_text(buf, start, end),
        })
        .collect();
    // The render snapshot drops its `Arc` clone at the end of each frame, so the
    // map is normally unique here and is updated in place. Cloning only happens
    // while a snapshot is still alive, which keeps that snapshot unchanged.
    let dm = Arc::make_mut(&mut win.display_map);
    dm.set_folds(folds);
    // Rows keep their layout only while the same hints stay on the same text.
    let hints = buf.inlays();
    let replaced = !same_buffer || win.cached_params.5 != hints.generation();
    if replaced && !(dm.inlays().is_empty() && hints.spans().is_empty()) {
        dm.clear_built_cache();
    }
    dm.set_inlays(Arc::clone(hints.spans()));
    if let Some(BufferEdits::Incremental(input_edits)) = edits
        && same_buffer
    {
        dm.rebuild_with_edits(
            buf.rope(),
            input_edits,
            win.viewport.0,
            win.options.wrap,
            win.options.breakindent,
            win.options.tabstop,
        );
    } else {
        if matches!(edits, Some(BufferEdits::Reset)) {
            dm.clear_built_cache();
        }
        dm.rebuild(
            buf.rope(),
            win.viewport.0,
            win.options.wrap,
            win.options.breakindent,
            win.options.tabstop,
        );
    }
    win.cached_buffer_id = win.buffer_id;
    win.cached_version = buf.version();
    win.cached_params = params;
}

/// Scrolls `win` so that its cursor is visible with `scrolloff` rows around
/// it. Virtual lines (decision 0031) take screen rows between buffer lines,
/// so they count when the cursor is near the bottom.
pub(super) fn ensure_cursor_visible_in_window(win: &mut WindowState, buf: &Buffer) {
    if win.held_layout.is_some() {
        return;
    }
    let (buf_row, byte_col) = cursor_row_byte_col_for(win.cursor, buf);
    let vis = win
        .display_map
        .buffer_to_visual(buf_row, byte_col, buf.rope());

    let total_vrows = win.display_map.visual_line_count().max(1);
    let view_rows = usize::from(win.viewport.1).max(1);
    let scrolloff = usize::from(win.options.scrolloff).min(view_rows.saturating_sub(1) / 2);

    // As in Neovim, `scrolloff` asks for no rows below the last line.
    let below = scrolloff.min(total_vrows.saturating_sub(vis.row.0 + 1));

    let mut top = win.top_visual_row.0.min(total_vrows.saturating_sub(1));
    if vis.row.0 < top + scrolloff {
        top = vis.row.0.saturating_sub(scrolloff);
    } else if vis.row.0 >= top + view_rows - below {
        top = (vis.row.0 + below + 1).saturating_sub(view_rows);
    }
    while top < vis.row.0 && screen_rows(win, top, vis.row.0) + below > view_rows {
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

/// Screen rows that visual rows `top..=last` take, with the virtual lines and
/// diagnostic messages drawn above the first visual row of each buffer line
/// among them.
fn screen_rows(win: &WindowState, top: usize, last: usize) -> usize {
    let rows = last - top + 1;
    let lines = shown_virtual_lines(win);
    if lines.is_none() && win.diagnostic_lines.is_empty() {
        return rows;
    }
    let extra: usize = (top..=last)
        .filter_map(|vrow| win.display_map.visual_row(VisualRow(vrow)))
        .filter(|entry| !entry.is_continuation)
        .map(|entry| {
            let count =
                |lines: &BTreeMap<_, Vec<_>>| lines.get(&entry.buffer_row).map_or(0, Vec::len);
            lines.map_or(0, |l| count(&l.before)) + count(&win.diagnostic_lines)
        })
        .sum();
    rows + extra
}
