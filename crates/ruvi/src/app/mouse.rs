//! Mouse input: clicks, drags, scrolling, fold markers and the tabline.

use std::time::Instant;

use ruvi_core::breakpoints::Breakpoint;

use crate::*;

/// Routes a mouse event to the active dialog, returning whether the screen changed.
pub(crate) fn dialog_mouse(
    mouse: MouseEvent,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &mut RuviConfig,
    grid: &CellGrid,
    frontend: &mut dyn Frontend,
    services: &mut RuntimeServices,
) -> bool {
    let Some(dialog) = editor.dialog() else {
        return false;
    };
    let input = app::dialog::input_for_mouse(dialog, mouse, grid.width(), grid.height());
    services.questions.click(input).is_some_and(|input| {
        app::dialog::feed(input, editor, modal, config, services, Some(frontend))
    })
}

/// Forgets the tab under the mouse once `input` shows that the pointer is, or
/// may be, elsewhere. Alacritty doesn't say when the pointer leaves its window,
/// so the next key or the loss of the focus ends it. Returns `true` when a tab
/// went dark.
pub(crate) fn leave_tab(input: &InputEvent, editor: &mut EditorState) -> bool {
    let left = match *input {
        // Whatever is over the editor and takes the mouse.
        InputEvent::Mouse(mouse) => mouse.kind == MouseKind::Moved && mouse.row != 0,
        InputEvent::Key(key) => map_ui_key_event(key).is_some(),
        InputEvent::Paste(_) | InputEvent::FocusLost => true,
        InputEvent::FocusGained | InputEvent::Resize { .. } => false,
    };
    left && editor.set_hovered_tab(None)
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn handle_mouse_event(
    mouse: MouseEvent,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    grid: &CellGrid,
) -> bool {
    match mouse.kind {
        MouseKind::ScrollDown | MouseKind::ScrollUp => {
            let delta = if matches!(mouse.kind, MouseKind::ScrollDown) {
                MOUSE_SCROLL_LINES.cast_signed()
            } else {
                -MOUSE_SCROLL_LINES.cast_signed()
            };
            if app::cursor_float::handle_mouse_scroll(mouse, editor, modal, grid, delta) {
                return true;
            }
            let (rects, _, _) = editor.compute_tab_layout(grid.width(), grid.height());
            let target_win = rects
                .iter()
                .find(|wr| rect_contains(wr.rect, mouse.column, mouse.row))
                .map_or_else(|| editor.active_window_id(), |wr| wr.window_id);
            editor.scroll_window_vertical(target_win, delta).is_some()
        }
        MouseKind::Down(MouseButton::Left) => {
            let term_cols = grid.width();
            let term_rows = grid.height();

            // Row 0 displays the tabline (`showtabline`, default with >= 2 tabpages).
            if editor.tabline_shown(term_rows) && mouse.row == 0 {
                return tabline_click(mouse.column, editor, modal, (term_cols, term_rows));
            }

            let (rects, _, _) = editor.compute_tab_layout(term_cols, term_rows);
            let Some(wr) = rects
                .iter()
                .find(|wr| rect_contains(wr.rect, mouse.column, mouse.row))
                .copied()
            else {
                return false;
            };

            let focus_changed = wr.window_id != editor.active_window_id();
            if focus_changed {
                modal.exit_visual_on_focus_change();
                editor.focus_window(wr.window_id);
                if viewports_need_sync(editor, term_cols, term_rows) {
                    sync_viewport(editor, term_cols, term_rows);
                }
            }

            if let Some(row) = fold_marker_hit(editor, wr.rect, mouse.column, mouse.row)
                && editor.toggle_fold_starting_at(row)
            {
                return true;
            }
            if click_breakpoint(editor, wr.rect, mouse.column, mouse.row) {
                return true;
            }

            modal.mouse_press(editor);

            let in_diff_mode = editor.window(wr.window_id).is_some_and(|w| w.diff_mode);
            let diff_fillers = if in_diff_mode {
                if viewports_need_sync(editor, term_cols, term_rows) {
                    sync_viewport(editor, term_cols, term_rows);
                }
                editor.window_diff_filler_before(wr.window_id)
            } else {
                None
            };

            let target_char = editor.window(wr.window_id).and_then(|win| {
                let buf = editor.buffer(win.buffer_id)?;
                window_click_to_char_idx(
                    mouse.column,
                    mouse.row,
                    wr.rect,
                    win,
                    buf,
                    modal.mode(),
                    diff_fillers.as_deref(),
                )
            });

            if let Some(ch) = target_char {
                editor.set_cursor(ch);
                true
            } else {
                focus_changed
            }
        }
        MouseKind::Drag(MouseButton::Left) => {
            // Neovim `<LeftDrag>`: selection stays inside the window where the press landed
            // (the active one), so drags over other windows or the tabline are ignored.
            let term_cols = grid.width();
            let term_rows = grid.height();
            if editor.tabline_shown(term_rows) && mouse.row == 0 {
                return false;
            }
            let active = editor.active_window_id();
            let (rects, _, _) = editor.compute_tab_layout(term_cols, term_rows);
            let Some(wr) = rects.iter().find(|wr| wr.window_id == active).copied() else {
                return false;
            };
            let diff_fillers = if editor.window(active).is_some_and(|w| w.diff_mode) {
                editor.window_diff_filler_before(active)
            } else {
                None
            };
            // Neovim lets a drag past the end of a line select its line break, so clamp
            // like Insert mode (cursor may sit one past the last char).
            let target_char = editor.window(active).and_then(|win| {
                let buf = editor.buffer(win.buffer_id)?;
                window_click_to_char_idx(
                    mouse.column,
                    mouse.row,
                    wr.rect,
                    win,
                    buf,
                    Mode::Insert,
                    diff_fillers.as_deref(),
                )
            });
            let Some(ch) = target_char else {
                return false;
            };
            modal.mouse_drag(editor, ch).is_ok()
        }
        MouseKind::Moved => {
            let hovered = if editor.tabline_shown(grid.height()) {
                let tabs = editor.tab_snapshots();
                tabline_hit_test(
                    &tabs,
                    editor.tab_close(),
                    grid.width(),
                    mouse.column,
                    mouse.row,
                )
            } else {
                None
            };
            editor.set_hovered_tab(hovered)
        }
        _ => false,
    }
}

/// A left click on the tabline row: a tab's close icon closes that tab, a tab
/// switches to it, and a double click keeps the preview tab. Returns `true`
/// when something changed.
fn tabline_click(
    column: u16,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    (term_cols, term_rows): (u16, u16),
) -> bool {
    let tabs = editor.tab_snapshots();
    let tab_close = editor.tab_close().clone();
    if let Some(tab) = tabline_tab_close_hit(&tabs, &tab_close, term_cols, column, 0) {
        if tab == editor.active_tab_id() {
            modal.exit_visual_on_focus_change();
        }
        if modal.close_tab(tab, editor).is_err() {
            return false;
        }
        let _ = editor.set_hovered_tab(None);
    } else {
        let Some(target) = tabline_hit_test(&tabs, &tab_close, term_cols, column, 0) else {
            return false;
        };
        let double = editor.click_tab(target, Instant::now());
        if target != editor.active_tab_id() {
            modal.exit_visual_on_focus_change();
            editor.switch_tab(target);
        } else if !(double && editor.pin(editor.active_buffer_id())) {
            return false;
        }
    }
    if viewports_need_sync(editor, term_cols, term_rows) {
        sync_viewport(editor, term_cols, term_rows);
    }
    true
}

pub(crate) const fn rect_contains(rect: Rect, col: u16, row: u16) -> bool {
    col >= rect.col
        && col < rect.col.saturating_add(rect.width)
        && row >= rect.row
        && row < rect.row.saturating_add(rect.height)
}

/// The buffer row whose fold marker (after the line numbers, `foldcolumn`)
/// the active window shows at screen `(col, row)`.
pub(crate) fn fold_marker_hit(
    editor: &EditorState,
    rect: Rect,
    col: u16,
    row: u16,
) -> Option<usize> {
    let win = editor.active_window();
    let line_count = editor.buffer(win.buffer_id)?.len_lines();
    let offset = fold_marker_offset(line_count, &win.options)?;
    let gutter = gutter_width(line_count, &win.options).min(rect.width.saturating_sub(1));
    if offset >= gutter || col != rect.col + offset {
        return None;
    }
    gutter_row(win, rect, row)
}

/// The line whose signs or number are at `(col, row)`, in the active window
/// at `rect`, when it can have a breakpoint.
pub(crate) fn breakpoint_row_at(
    editor: &EditorState,
    rect: Rect,
    col: u16,
    row: u16,
) -> Option<usize> {
    let win = editor.active_window();
    let lines = editor.active_buffer().len_lines();
    let (signs, number, _) = gutter_parts(lines, &win.options);
    let inside = (rect.col..rect.col + (signs + number).min(rect.width)).contains(&col);
    let can = win.options.signcolumn && editor.takes_breakpoints(win.buffer_id);
    (inside && can).then(|| gutter_row(win, rect, row))?
}

/// Puts or takes away the breakpoint of the line whose signs or number are
/// at `(col, row)`. Returns whether there is such a line.
fn click_breakpoint(editor: &mut EditorState, rect: Rect, col: u16, row: u16) -> bool {
    let id = editor.active_buffer_id();
    let Some(row) = breakpoint_row_at(editor, rect, col, row) else {
        return false;
    };
    let new = editor.active_buffer().breakpoints().get(row).is_none();
    editor.set_breakpoint(id, row, new.then(Breakpoint::default));
    true
}

/// The line that starts at the screen's `row` in the window at `rect`.
fn gutter_row(win: &WindowState, rect: Rect, row: u16) -> Option<usize> {
    if win.diff_mode || row < rect.row {
        return None;
    }
    let rel_row = usize::from(row - rect.row);
    if rel_row >= usize::from(win.text_rows(rect.height)) {
        return None;
    }
    let entry = win
        .display_map()
        .visual_row(VisualRow(win.top_visual_row.0 + rel_row))?;
    (!entry.is_continuation).then_some(entry.buffer_row.0)
}

pub(crate) fn window_click_to_char_idx(
    mouse_col: u16,
    mouse_row: u16,
    win_rect: Rect,
    win: &WindowState,
    buf: &Buffer,
    mode: Mode,
    diff_filler_before: Option<&BTreeMap<BufferRow, u16>>,
) -> Option<CharIdx> {
    if !rect_contains(win_rect, mouse_col, mouse_row) {
        return None;
    }

    // A list's entries start under its panel's title; a click takes the row.
    let (above, below) = win.rows_around(win_rect.height);
    let rel_row = (mouse_row - win_rect.row).checked_sub(above)?;
    let rel_col = if win.qf_kind.is_some() {
        0
    } else {
        mouse_col - win_rect.col
    };
    let text_rows = win_rect.height.saturating_sub(above + below);
    if rel_row >= text_rows {
        return None;
    }

    let line_count = buf.len_lines().max(1);
    let gutter = gutter_width(line_count, &win.options).min(win_rect.width.saturating_sub(1));
    let dm = win.display_map();

    let vrow_idx = if let Some(fillers) = diff_filler_before.filter(|m| !m.is_empty()) {
        let mut cur_vrow = win.top_visual_row.0;
        let mut screen_offset: u16 = 0;
        let mut filler_checked_row: Option<BufferRow> = None;
        let mut pending_fillers: u16 = 0;
        let mut resolved: Option<usize> = None;

        while screen_offset < text_rows {
            let Some(entry) = dm.visual_row(VisualRow(cur_vrow)) else {
                break;
            };
            if !entry.is_continuation && filler_checked_row != Some(entry.buffer_row) {
                filler_checked_row = Some(entry.buffer_row);
                pending_fillers = fillers.get(&entry.buffer_row).copied().unwrap_or(0);
            }
            if pending_fillers > 0 {
                pending_fillers -= 1;
                if screen_offset == rel_row {
                    return None;
                }
                screen_offset += 1;
                continue;
            }
            if screen_offset == rel_row {
                resolved = Some(cur_vrow);
                break;
            }
            cur_vrow += 1;
            screen_offset += 1;
        }
        resolved?
    } else {
        let idx = win.top_visual_row.0 + usize::from(rel_row);
        dm.visual_row(VisualRow(idx))?;
        idx
    };

    let left_col = if win.options.wrap { 0 } else { win.left_col.0 };
    let vcol = left_col + usize::from(rel_col.saturating_sub(gutter));
    let rope = buf.rope();
    let bp = dm.visual_to_buffer(VisualRow(vrow_idx), DisplayCol(vcol), rope);

    if bp.row.0 >= buf.len_lines() {
        return None;
    }

    let line_slice = rope.line(bp.row.0);
    let mut content_chars = line_slice.len_chars();
    if content_chars > 0 && line_slice.char(content_chars - 1) == '\n' {
        content_chars -= 1;
    }
    if content_chars > 0 && line_slice.char(content_chars - 1) == '\r' {
        content_chars -= 1;
    }

    let line_start_byte = rope.line_to_byte(bp.row.0);
    let line_start_char = rope.line_to_char(bp.row.0);
    let raw_char = rope.byte_to_char((line_start_byte + bp.byte_col).min(buf.len_bytes()));
    let rel_char = raw_char.saturating_sub(line_start_char);
    let max_rel_char = if matches!(mode, Mode::Insert | Mode::Select) {
        content_chars
    } else {
        content_chars.saturating_sub(1)
    };
    Some(CharIdx(line_start_char + rel_char.min(max_rel_char)))
}

#[cfg(test)]
#[path = "mouse_tests.rs"]
mod tests;
