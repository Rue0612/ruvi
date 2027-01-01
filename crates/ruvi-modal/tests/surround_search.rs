#![forbid(unsafe_code)]
//! `sa` takes a search as its motion, like any operator.

use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ModalEngine, Mode, ScopeContext};

/// The text, mode and message after `keys`.
fn run(text: &str, keys: &str) -> (String, Mode, Option<String>) {
    let mut editor = EditorState::new();
    editor.open_text(text, None);
    let mut modal = ModalEngine::new();
    modal.set_surround(Some(20));
    for ch in keys.chars() {
        let code = match ch {
            '\r' => KeyCode::Enter,
            ch => KeyCode::Char(ch),
        };
        let modifiers = KeyModifiers::NONE;
        let ctx = ScopeContext::new(editor.active_buffer_id());
        for action in modal.handle_key(KeyPress { code, modifiers }, &ctx) {
            // What fails is in the message.
            let _ = modal.execute_action(action, &mut editor);
        }
    }
    let text = editor.active_buffer().rope().to_string();
    let message = modal.status_message().map(str::to_owned);
    (text, modal.mode(), message)
}

fn assert_run(text: &str, keys: &str, expected: &str) {
    let (text, mode, _) = run(text, keys);
    assert_eq!((text.as_str(), mode), (expected, Mode::Normal), "{keys:?}");
}

#[test]
fn surrounds_up_to_the_match_of_a_search() {
    assert_run("foo bar", "sa/bar\r)", "(foo )bar");
    assert_run("foo bar", "$sa?oo\r]", "f[oo ba]r");
    assert_run("foo bar", "2sa/bar\r)", "((foo ))bar");
}

#[test]
fn surrounds_up_to_a_repeated_or_word_search() {
    assert_run("a x b x", "/x\r0san)", "(a )x b x");
    assert_run("go to go", "sa*\"", "\"go to \"go");
}

/// The search comes back to the cursor, so the next key is a command again.
#[test]
fn says_so_when_the_search_passed_over_no_text() {
    let (text, mode, message) = run("foo bar", "2sa/foo\rx");
    assert_eq!((text.as_str(), mode), ("oo bar", Mode::Normal));
    assert!(message.is_some_and(|m| m.contains("surround")));
}

#[test]
fn says_when_the_pattern_is_not_there() {
    let (text, mode, message) = run("foo bar", "sa/nope\r");
    assert_eq!((text.as_str(), mode), ("foo bar", Mode::Normal));
    assert!(message.is_some_and(|m| m.contains("E486")));
}
