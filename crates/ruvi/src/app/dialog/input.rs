//! What the keys and the mouse say to the dialog.

use ruvi_core::overlays::{DialogInput, DialogSnapshot};
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_tui::ui::{MouseButton, MouseEvent, MouseKind, dialog_hit_test};

/// Decodes a key for the dialog. `None` for keys it ignores; the dialog
/// still swallows them, because it blocks the editor while it is open.
pub(crate) fn input_for_key(key: KeyPress) -> Option<DialogInput> {
    let ctrl = key.modifiers.ctrl;
    let plain = !ctrl && !key.modifiers.alt;
    Some(match key.code {
        KeyCode::Down => DialogInput::Next,
        KeyCode::Up => DialogInput::Prev,
        KeyCode::Tab => DialogInput::SelectNext,
        KeyCode::BackTab => DialogInput::SelectPrev,
        KeyCode::Char('n') if ctrl => DialogInput::SelectNext,
        KeyCode::Char('p') if ctrl => DialogInput::SelectPrev,
        KeyCode::Char('c') if ctrl => DialogInput::Cancel,
        KeyCode::Enter => DialogInput::Confirm,
        KeyCode::Esc => DialogInput::Cancel,
        KeyCode::Char('j') if plain => DialogInput::Next,
        KeyCode::Char('k') if plain => DialogInput::Prev,
        KeyCode::Char('q') if plain => DialogInput::Cancel,
        KeyCode::Char(letter) if plain => DialogInput::Shortcut(letter),
        _ => return None,
    })
}

/// Decodes a mouse event for the dialog on a `cols` x `rows` screen.
pub(crate) fn input_for_mouse(
    dialog: &DialogSnapshot,
    mouse: MouseEvent,
    cols: u16,
    rows: u16,
) -> Option<DialogInput> {
    match mouse.kind {
        MouseKind::ScrollDown => Some(DialogInput::Next),
        MouseKind::ScrollUp => Some(DialogInput::Prev),
        MouseKind::Down(MouseButton::Left) => {
            dialog_hit_test(dialog, cols, rows, mouse.row, mouse.column).map(DialogInput::Pick)
        }
        _ => None,
    }
}
