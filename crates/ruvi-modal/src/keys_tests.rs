use super::*;

fn ctx() -> ScopeContext {
    ScopeContext::new(BufferId(1))
}

#[test]
fn insert_longest_prefix_replay_on_timeout_and_mismatch() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("hello", None);
    let c = ctx();

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Insert),
            "ab",
            Action::Custom(CommandId::new("ab")),
            "short insert map",
        )
        .unwrap();
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Insert),
            "abcd",
            Action::Custom(CommandId::new("abcd")),
            "long insert map",
        )
        .unwrap();

    engine
        .execute_action(Action::EnterInsert(InsertPos::LineEnd), &mut editor)
        .unwrap();

    // Longest exact prefix ("ab") resolves on timeout, then trailing 'c' replays.
    assert_eq!(engine.handle_key(KeyPress::char('a'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('b'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('c'), &c), [] as [_; 0]);
    assert_eq!(
        engine.on_timeout(),
        vec![
            Action::Custom(CommandId::new("ab")),
            Action::InsertChar('c')
        ]
    );
    assert!(engine.pending_timeout().is_none());

    // Longest exact prefix ("ab") resolves on mismatch, then trailing 'c' and new 'x' replay in order.
    assert_eq!(engine.handle_key(KeyPress::char('a'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('b'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('c'), &c), [] as [_; 0]);
    assert_eq!(
        engine.handle_key(KeyPress::char('x'), &c),
        vec![
            Action::Custom(CommandId::new("ab")),
            Action::InsertChar('c'),
            Action::InsertChar('x'),
        ]
    );
    assert!(engine.pending_timeout().is_none());
}

#[test]
fn command_longest_prefix_replay_on_timeout_and_mismatch() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("hello", None);
    let c = ctx();

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Command),
            "ab",
            Action::Custom(CommandId::new("cmd_ab")),
            "short command map",
        )
        .unwrap();
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Command),
            "abcd",
            Action::Custom(CommandId::new("cmd_abcd")),
            "long command map",
        )
        .unwrap();

    engine
        .execute_action(Action::EnterCommand, &mut editor)
        .unwrap();

    // Longest exact prefix ("ab") resolves on timeout, then trailing 'c' replays.
    assert_eq!(engine.handle_key(KeyPress::char('a'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('b'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('c'), &c), [] as [_; 0]);
    assert_eq!(
        engine.on_timeout(),
        vec![
            Action::Custom(CommandId::new("cmd_ab")),
            Action::CommandInput('c'),
        ]
    );
    assert!(engine.pending_timeout().is_none());

    // Longest exact prefix ("ab") resolves on mismatch, then trailing 'c' and new 'x' replay in order.
    assert_eq!(engine.handle_key(KeyPress::char('a'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('b'), &c), [] as [_; 0]);
    assert_eq!(engine.handle_key(KeyPress::char('c'), &c), [] as [_; 0]);
    assert_eq!(
        engine.handle_key(KeyPress::char('x'), &c),
        vec![
            Action::Custom(CommandId::new("cmd_ab")),
            Action::CommandInput('c'),
            Action::CommandInput('x'),
        ]
    );
    assert!(engine.pending_timeout().is_none());
}
