use super::*;

/// The text after `keys`, and the message they leave.
fn typed(text: &str, keys: &str) -> (String, Option<String>) {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text(text, None);
    for &key in KeySequence::parse(keys).unwrap().as_slice() {
        let ctx = build_scope_ctx(&editor);
        for action in engine.handle_key(key, &ctx) {
            let _ = engine.execute_action(action, &mut editor);
        }
    }
    let message = engine.state().status_message;
    (editor.active_buffer().rope().to_string(), message)
}

#[test]
fn what_you_type_after_a_stopped_macro_still_runs() {
    assert_eq!(typed("a\nb", "qajq@ax").0, "a\n\n");
    assert_eq!(typed("a\nb", "qajq@a:norm x<CR>").0, "a\n\n");
}

#[test]
fn a_vim_key_ignores_the_shortcut_on_it_once() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("ab", None);
    let scope = KeyScope::Global(Mode::Normal);
    let bound = engine
        .registry_mut()
        .bind_notation(scope, "x", Action::NoOp, "");
    bound.unwrap();
    let ctx = build_scope_ctx(&editor);
    for action in engine.handle_vim_key(KeyPress::char('x'), &ctx) {
        engine.execute_action(action, &mut editor).unwrap();
    }
    assert_eq!(editor.active_buffer().rope().to_string(), "b");
    assert_eq!(engine.handle_key(KeyPress::char('x'), &ctx), [Action::NoOp]);
}

#[test]
fn a_control_character_becomes_its_key_again() {
    let mut keys = vec![
        KeyPress::new(KeyCode::Esc, KeyModifiers::NONE),
        KeyPress::new(KeyCode::Enter, KeyModifiers::NONE),
    ];
    keys.extend(['a', 'r', 'w'].map(|ch| KeyPress::new(KeyCode::Char(ch), KeyModifiers::CTRL)));
    for key in keys {
        assert_eq!(control_char_of(key).map(key_for), Some(key));
    }
    assert_eq!(control_char_of(KeyPress::char('a')), None);
}

#[test]
fn a_key_without_a_character_types_nothing_in_the_command_line() {
    let (text, message) = typed("ab", ":s/a/<C-v><Left>c/");
    assert_eq!(text, "ab");
    assert_eq!(message.as_deref(), Some("No command for <C-v><Left>"));
    assert_eq!(typed("ab", ":s/a/<C-v>010c/<CR>").0, "cb");
}
