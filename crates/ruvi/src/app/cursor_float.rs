//! Keyboard scrolling, `Esc` dismissal, and mouse-wheel routing for
//! overflowing non-selectable cursor floats.

use ruvi_core::editor::diagnostics::FloatMode;
use ruvi_tui::ui::cursor_float_layout;

use crate::*;

/// Handles keyboard scrolling (`<C-d>`, `<C-u>`, `<PageDown>`, `<PageUp>`) for
/// overflowing non-selectable cursor floats and `<Esc>` dismissal in Normal mode.
/// Returns `true` when the key was consumed.
pub(crate) fn handle_key(
    key: KeyPress,
    editor: &mut EditorState,
    modal: &ModalEngine,
    grid: &CellGrid,
) -> bool {
    if key == KeyPress::new(ModalKeyCode::Esc, ModalKeyModifiers::NONE)
        && modal.mode() == Mode::Normal
        && modal.pending_command().is_none()
        && editor.close_cursor_float(FloatMode::Normal)
    {
        return true;
    }

    let Some(direction) = scroll_direction(key) else {
        return false;
    };
    let Some(float_mode) = active_float_mode(modal.mode()) else {
        return false;
    };
    let Some(float) = editor.cursor_float_for(float_mode) else {
        return false;
    };
    let Some(anchor) = grid.cursor_pos() else {
        return false;
    };
    let Some(layout) = cursor_float_layout(float, anchor, (grid.width(), grid.height())) else {
        return false;
    };
    if !layout.overflows() {
        return false;
    }

    let step = (layout.max_lines / 2).max(1);
    let step_signed = isize::try_from(step).unwrap_or(isize::MAX);
    let delta = if direction > 0 {
        step_signed
    } else {
        -step_signed
    };
    editor.scroll_cursor_float(delta, layout.max_scroll_offset())
}

/// Routes mouse wheel scroll events over an open overflowing non-selectable
/// cursor float to scroll the float instead of the editor window behind it.
pub(crate) fn handle_mouse_scroll(
    mouse: MouseEvent,
    editor: &mut EditorState,
    modal: &ModalEngine,
    grid: &CellGrid,
    delta: isize,
) -> bool {
    let Some(float_mode) = active_float_mode(modal.mode()) else {
        return false;
    };
    let Some(float) = editor.cursor_float_for(float_mode) else {
        return false;
    };
    let Some(anchor) = grid.cursor_pos() else {
        return false;
    };
    let Some(layout) = cursor_float_layout(float, anchor, (grid.width(), grid.height())) else {
        return false;
    };
    if !layout.overflows() || !layout.contains(mouse.column, mouse.row) {
        return false;
    }
    editor.scroll_cursor_float(delta, layout.max_scroll_offset())
}

const fn active_float_mode(mode: Mode) -> Option<FloatMode> {
    match mode {
        Mode::Normal => Some(FloatMode::Normal),
        Mode::Insert => Some(FloatMode::Insert),
        _ => None,
    }
}

fn scroll_direction(key: KeyPress) -> Option<i8> {
    if key.modifiers == ModalKeyModifiers::CTRL {
        match key.code {
            ModalKeyCode::Char('d') => Some(1),
            ModalKeyCode::Char('u') => Some(-1),
            _ => None,
        }
    } else if key.modifiers == ModalKeyModifiers::NONE {
        match key.code {
            ModalKeyCode::PageDown => Some(1),
            ModalKeyCode::PageUp => Some(-1),
            _ => None,
        }
    } else {
        None
    }
}

#[cfg(test)]
#[path = "cursor_float_tests.rs"]
mod tests;
