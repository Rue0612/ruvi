//! Keys and mouse of the standard choice dialog
//! ([`ruvi_core::overlays::DialogSnapshot`]), and where its answer goes.
//!
//! The keys are the ones the code action menu reads: `j` / `k`, the arrows,
//! `<C-n>` / `<C-p>` and `<Tab>` / `<S-Tab>` move, `<CR>` chooses, a number
//! picks that answer, an answer's shortcut letter picks it, and `<Esc>`,
//! `q` or `<C-c>` cancel. The mouse wheel moves and a click on an answer
//! picks it.

use ruvi_core::overlays::{DialogInput, DialogOutcome, DialogSnapshot};
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_tui::ui::{MouseButton, MouseEvent, MouseKind, dialog_hit_test};

use crate::*;

/// Decodes a key for the dialog. `None` for keys it ignores; the dialog
/// still swallows them, because it blocks the editor while it is open.
pub(crate) fn input_for_key(key: KeyPress) -> Option<DialogInput> {
    let ctrl = key.modifiers.ctrl;
    let plain = !ctrl && !key.modifiers.alt;
    Some(match key.code {
        KeyCode::Down | KeyCode::Tab => DialogInput::Next,
        KeyCode::Up | KeyCode::BackTab => DialogInput::Prev,
        KeyCode::Char('n') if ctrl => DialogInput::Next,
        KeyCode::Char('p') if ctrl => DialogInput::Prev,
        KeyCode::Char('c') if ctrl => DialogInput::Cancel,
        KeyCode::Enter => DialogInput::Confirm,
        KeyCode::Esc => DialogInput::Cancel,
        KeyCode::Char('j') if plain => DialogInput::Next,
        KeyCode::Char('k') if plain => DialogInput::Prev,
        KeyCode::Char('q') if plain => DialogInput::Cancel,
        KeyCode::Char(digit @ '1'..='9') if plain => {
            let number = digit.to_digit(10)? as usize;
            DialogInput::Pick(number - 1)
        }
        KeyCode::Char(letter) if plain => DialogInput::Shortcut(letter),
        _ => return None,
    })
}

/// Decodes a mouse event for the dialog on a `cols` x `rows` screen.
pub(crate) fn input_for_mouse(
    dialog: &DialogSnapshot,
    mouse: &MouseEvent,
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

/// Feeds `input` to the open dialog. When it is answered, closes it and
/// hands the answer to its owner (today only the language server trust
/// question uses the dialog). Returns whether the screen changed.
pub(crate) fn feed(
    input: DialogInput,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let Some(dialog) = editor.dialog_mut() else {
        return false;
    };
    let before = dialog.selected;
    match dialog.input(input) {
        DialogOutcome::Open => dialog.selected != before,
        DialogOutcome::Chosen(choice) => {
            editor.set_dialog(None);
            if let Some(message) = services
                .lsp
                .as_mut()
                .and_then(|lsp| lsp.answer_trust(choice))
            {
                modal.set_status_message(Some(message));
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvi_modal::KeyModifiers;

    fn press(code: KeyCode) -> KeyPress {
        KeyPress::new(code, KeyModifiers::default())
    }

    fn ctrl(c: char) -> KeyPress {
        KeyPress::new(
            KeyCode::Char(c),
            KeyModifiers {
                ctrl: true,
                ..KeyModifiers::default()
            },
        )
    }

    #[test]
    fn keys_move_choose_pick_and_cancel() {
        let cases = [
            (press(KeyCode::Char('j')), Some(DialogInput::Next)),
            (press(KeyCode::Down), Some(DialogInput::Next)),
            (ctrl('n'), Some(DialogInput::Next)),
            (press(KeyCode::Tab), Some(DialogInput::Next)),
            (press(KeyCode::Char('k')), Some(DialogInput::Prev)),
            (press(KeyCode::Up), Some(DialogInput::Prev)),
            (ctrl('p'), Some(DialogInput::Prev)),
            (press(KeyCode::BackTab), Some(DialogInput::Prev)),
            (press(KeyCode::Enter), Some(DialogInput::Confirm)),
            (press(KeyCode::Esc), Some(DialogInput::Cancel)),
            (press(KeyCode::Char('q')), Some(DialogInput::Cancel)),
            (ctrl('c'), Some(DialogInput::Cancel)),
            (press(KeyCode::Char('2')), Some(DialogInput::Pick(1))),
            (press(KeyCode::Char('y')), Some(DialogInput::Shortcut('y'))),
            (press(KeyCode::Left), None),
            (ctrl('x'), None),
        ];
        for (key, want) in cases {
            assert_eq!(input_for_key(key), want, "{key:?}");
        }
    }
}
