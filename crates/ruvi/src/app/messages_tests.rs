//! Keys on the hit-enter and more prompts, checked against what Neovim does
//! on a 20x8 screen (see `ruvi-core/tests/message_pager_oracle.rs`).

use ruvi_core::editor::EditorState;
use ruvi_modal::scopes::{KeymapRegistry, Leaders};
use ruvi_modal::{KeyPress, ModalEngine};

use super::{PromptOutcome, key};

const SCREEN: (u16, u16) = (20, 8);
const LONG: &str = "abcdefghijklmnopqrstuvwxyz0123456789";

fn twelve_lines() -> String {
    (1..=12)
        .map(|n| format!("l{n}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn with_message(message: &str) -> (EditorState, ModalEngine) {
    let mut modal = ModalEngine::new();
    modal.set_status_message(Some(message.to_owned()));
    (EditorState::new(), modal)
}

fn press(editor: &mut EditorState, modal: &mut ModalEngine, kp: KeyPress) -> PromptOutcome {
    key(kp, editor, modal, SCREEN)
}

#[test]
fn a_message_that_fits_leaves_keys_to_the_editor() {
    let (mut editor, mut modal) = with_message("short");
    let outcome = press(&mut editor, &mut modal, KeyPress::char('j'));
    assert_eq!(outcome, PromptOutcome::NoPrompt);
    assert_eq!(modal.status_message(), Some("short"));
}

#[test]
fn enter_esc_and_ctrl_c_close_the_hit_enter_prompt() {
    let closing = [
        KeyPress::new(ruvi_modal::KeyCode::Enter, ruvi_modal::KeyModifiers::NONE),
        KeyPress::new(ruvi_modal::KeyCode::Esc, ruvi_modal::KeyModifiers::NONE),
        KeyPress::ctrl('c'),
    ];
    for kp in closing {
        let (mut editor, mut modal) = with_message(LONG);
        assert_eq!(
            press(&mut editor, &mut modal, kp),
            PromptOutcome::Took,
            "{kp:?}"
        );
        assert_eq!(modal.status_message(), None, "{kp:?}");
    }
}

#[test]
fn other_keys_close_the_hit_enter_prompt_and_run() {
    // `:` must reach the editor so it opens the command line, as in Vim.
    for ch in [':', 'j', 'x'] {
        let (mut editor, mut modal) = with_message("a\nb");
        let outcome = press(&mut editor, &mut modal, KeyPress::char(ch));
        assert_eq!(outcome, PromptOutcome::Closed, "{ch:?}");
        assert_eq!(modal.status_message(), None, "{ch:?}");
    }
}

#[test]
fn the_more_prompt_scrolls_and_q_quits() {
    let message = twelve_lines();
    let (mut editor, mut modal) = with_message(&message);
    let outcome = press(&mut editor, &mut modal, KeyPress::char('j'));
    assert_eq!(outcome, PromptOutcome::Took);
    assert_eq!(editor.message_pager().top_for(&message), 1);
    // An unknown key does nothing on the more prompt.
    let outcome = press(&mut editor, &mut modal, KeyPress::char('x'));
    assert_eq!(outcome, PromptOutcome::Took);
    assert_eq!(modal.status_message(), Some(message.as_str()));
    press(&mut editor, &mut modal, KeyPress::char('q'));
    assert_eq!(modal.status_message(), None);
    assert_eq!(editor.message_pager().top_for(&message), 0);
}

#[test]
fn space_pages_to_the_hit_enter_prompt_then_closes() {
    let message = twelve_lines();
    let (mut editor, mut modal) = with_message(&message);
    press(&mut editor, &mut modal, KeyPress::char(' '));
    assert_eq!(modal.status_message(), Some(message.as_str()));
    // The last page shows the hit-enter prompt, where Space closes.
    let outcome = press(&mut editor, &mut modal, KeyPress::char(' '));
    assert_eq!(outcome, PromptOutcome::Took);
    assert_eq!(modal.status_message(), None);
}

#[test]
fn colon_on_the_more_prompt_closes_it_for_a_command_line() {
    let (mut editor, mut modal) = with_message(&twelve_lines());
    let outcome = press(&mut editor, &mut modal, KeyPress::char(':'));
    assert_eq!(outcome, PromptOutcome::Closed);
    assert_eq!(modal.status_message(), None);
}

#[test]
fn a_confirm_prompt_keeps_its_keys() {
    let (mut editor, mut modal) = with_message(LONG);
    editor.set_confirm_prompt(Some("Save changes? (y/n)".to_owned()));
    let outcome = press(&mut editor, &mut modal, KeyPress::char('y'));
    assert_eq!(outcome, PromptOutcome::NoPrompt);
    assert_eq!(modal.status_message(), Some(LONG));
}

/// `<Space>` only closed the message, and the rest of `<leader>hah` then
/// wrote in the file.
#[test]
fn the_leader_key_closes_a_long_message_and_starts_its_shortcut() {
    let (mut editor, mut modal) = with_message(LONG);
    let outcome = press(&mut editor, &mut modal, KeyPress::char(' '));
    assert_eq!(outcome, PromptOutcome::Closed);
    assert_eq!(modal.status_message(), None);
}

#[test]
fn space_only_closes_a_long_message_when_it_is_not_the_leader_key() {
    let (mut editor, mut modal) = with_message(LONG);
    let comma = KeyPress::char(',');
    *modal.registry_mut() = KeymapRegistry::with_leaders(Leaders {
        leader: comma,
        localleader: comma,
    });
    let outcome = press(&mut editor, &mut modal, KeyPress::char(' '));
    assert_eq!(outcome, PromptOutcome::Took);
}
