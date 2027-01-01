//! Tests for dialog key decoding and `DialogState` ownership transitions.

use ruvi_core::overlays::DialogChoice;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};

use super::*;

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

fn trust_dialog() -> DialogSnapshot {
    DialogSnapshot::new(
        "Trust this folder?",
        vec!["Allow rust-analyzer?".into()],
        vec![
            DialogChoice::new("Trust", Some('y')),
            DialogChoice::new("Not now", Some('n')),
        ],
        1,
    )
}

#[test]
fn keys_move_choose_pick_and_cancel() {
    let cases = [
        (press(KeyCode::Char('j')), Some(DialogInput::Next)),
        (press(KeyCode::Down), Some(DialogInput::Next)),
        (ctrl('n'), Some(DialogInput::SelectNext)),
        (press(KeyCode::Tab), Some(DialogInput::SelectNext)),
        (press(KeyCode::Char('k')), Some(DialogInput::Prev)),
        (press(KeyCode::Up), Some(DialogInput::Prev)),
        (ctrl('p'), Some(DialogInput::SelectPrev)),
        (press(KeyCode::BackTab), Some(DialogInput::SelectPrev)),
        (press(KeyCode::Enter), Some(DialogInput::Confirm)),
        (press(KeyCode::Esc), Some(DialogInput::Cancel)),
        (press(KeyCode::Char('q')), Some(DialogInput::Cancel)),
        (ctrl('c'), Some(DialogInput::Cancel)),
        (press(KeyCode::Char('2')), Some(DialogInput::Shortcut('2'))),
        (press(KeyCode::Char('y')), Some(DialogInput::Shortcut('y'))),
        (press(KeyCode::Left), None),
        (ctrl('x'), None),
    ];
    for (key, want) in cases {
        assert_eq!(input_for_key(key), want, "{key:?}");
    }
}

#[test]
fn dialog_state_tracks_lsp_trust_choose_and_cancel() {
    let mut editor = EditorState::new();
    let mut state = DialogState::default();
    assert!(!state.is_open());

    assert!(state.open_lsp_trust(&mut editor, trust_dialog()));
    assert!(state.is_open());
    assert_eq!(state.owner(), Some(&DialogOwner::LspTrust(LspTrustPrompt)));
    // Opening another dialog while one is active is refused.
    assert!(!state.open_lsp_trust(&mut editor, trust_dialog()));

    // A question that was not drawn takes no answer.
    assert_eq!(
        state.feed_input(DialogInput::Confirm, &mut editor),
        Some(DialogAction::StillOpen { changed: false })
    );
    draw_for_test(&mut editor);

    // Safe by default: pressing Enter immediately picks Not now (index 1).
    assert_eq!(
        state.feed_input(DialogInput::Confirm, &mut editor),
        Some(DialogAction::Resolved {
            owner: DialogOwner::LspTrust(LspTrustPrompt),
            resolution: DialogResolution::Chosen(1),
        })
    );
    assert!(!state.is_open());
    assert!(editor.dialog().is_none());

    // Re-open, move to Trust (index 0), and confirm.
    assert!(state.open_lsp_trust(&mut editor, trust_dialog()));
    draw_for_test(&mut editor);
    assert_eq!(
        state.feed_input(DialogInput::Next, &mut editor),
        Some(DialogAction::StillOpen { changed: true })
    );
    assert_eq!(
        state.feed_input(DialogInput::Confirm, &mut editor),
        Some(DialogAction::Resolved {
            owner: DialogOwner::LspTrust(LspTrustPrompt),
            resolution: DialogResolution::Chosen(0),
        })
    );
    // Re-open and cancel via Esc -> maps to LSP trust fallback choice (1).
    assert!(state.open_lsp_trust(&mut editor, trust_dialog()));
    let action = state.feed_input(DialogInput::Cancel, &mut editor).unwrap();
    assert_eq!(
        action,
        DialogAction::Resolved {
            owner: DialogOwner::LspTrust(LspTrustPrompt),
            resolution: DialogResolution::Cancelled { fallback_choice: 1 },
        }
    );
    if let DialogAction::Resolved { resolution, .. } = action {
        assert_eq!(resolution.lsp_choice(), 1);
    }
}
#[test]
fn dialog_state_tracks_package_confirm_ownership() {
    let mut editor = EditorState::new();
    let mut state = DialogState::default();
    let dialog = DialogSnapshot::new(
        "Plugin demo: Allow package change?",
        vec!["Plugin demo wants to remove server:".into(), "taplo".into()],
        vec![
            DialogChoice::new("Deny", Some('n')),
            DialogChoice::new("Allow", Some('y')),
        ],
        0,
    );
    assert!(state.open_package_confirm(&mut editor, dialog));
    assert!(state.is_package_confirm());
    assert_eq!(state.owner(), Some(&DialogOwner::PackageConfirm));
    draw_for_test(&mut editor);
    assert_eq!(
        state.feed_input(DialogInput::Confirm, &mut editor),
        Some(DialogAction::Resolved {
            owner: DialogOwner::PackageConfirm,
            resolution: DialogResolution::Chosen(0),
        })
    );
    assert!(!state.is_package_confirm());
}
