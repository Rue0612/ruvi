use std::time::Duration;

use ruvi_core::editor::{BufferId, EditorState, FloatId};
use ruvi_modal::{
    Action, CommandId, Direction, DispatchOutcome, KeyPress, KeyScope, KeySequence, ModalEngine,
    Mode, ScopeContext,
};

fn dispatch(engine: &mut ModalEngine, notation: &str, ctx: &ScopeContext) -> Vec<Action> {
    let seq = KeySequence::parse(notation).unwrap();
    let mut actions = Vec::new();
    for &kp in seq.as_slice() {
        actions.extend(engine.handle_key(kp, ctx));
    }
    actions
}

#[test]
fn layered_scopes_enforce_popup_over_buffer_over_modefiletype_over_global() {
    let mut engine = ModalEngine::new();
    let buf_id = BufferId(42);
    let float_id = FloatId(7);

    let global_cmd = Action::Custom(CommandId::new("global"));
    let ft_cmd = Action::Custom(CommandId::new("filetype"));
    let buf_cmd = Action::Custom(CommandId::new("buffer"));
    let popup_cmd = Action::Custom(CommandId::new("popup"));

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Normal),
            "<leader>t",
            global_cmd.clone(),
            "global test",
        )
        .unwrap();

    let ctx_global = ScopeContext::new(buf_id);
    assert_eq!(
        dispatch(&mut engine, "<leader>t", &ctx_global),
        vec![global_cmd]
    );

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::ModeFiletype {
                mode: Mode::Normal,
                filetype: "rust".into(),
            },
            "<leader>t",
            ft_cmd.clone(),
            "ft test",
        )
        .unwrap();
    let ctx_ft = ScopeContext::new(buf_id).with_filetype("rust");
    assert_eq!(dispatch(&mut engine, "<leader>t", &ctx_ft), vec![ft_cmd]);

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Buffer(buf_id),
            "<leader>t",
            buf_cmd.clone(),
            "buffer test",
        )
        .unwrap();
    assert_eq!(dispatch(&mut engine, "<leader>t", &ctx_ft), vec![buf_cmd]);

    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Popup(float_id),
            "<leader>t",
            popup_cmd.clone(),
            "popup test",
        )
        .unwrap();
    let ctx_popup = ctx_ft.with_popup(float_id);
    assert_eq!(
        dispatch(&mut engine, "<leader>t", &ctx_popup),
        vec![popup_cmd]
    );
}

#[test]
fn default_bindings_wrap_window_focus_and_suspend() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    let ctx = ScopeContext::new(editor.active_buffer_id());

    assert!(editor.active_window().options.wrap);
    let uw = dispatch(&mut engine, "<leader>uw", &ctx);
    assert_eq!(uw, vec![Action::ToggleWrap]);
    assert_eq!(
        engine.execute_action(uw[0].clone(), &mut editor).unwrap(),
        DispatchOutcome::ToggleWrap(false)
    );
    assert!(!editor.active_window().options.wrap);

    for (notation, dir) in [
        ("<C-Left>", Direction::Left),
        ("<C-Down>", Direction::Down),
        ("<C-Up>", Direction::Up),
        ("<C-Right>", Direction::Right),
    ] {
        let actions = dispatch(&mut engine, notation, &ctx);
        assert_eq!(actions, vec![Action::FocusWindow(dir)]);
        assert_eq!(
            engine
                .execute_action(actions[0].clone(), &mut editor)
                .unwrap(),
            DispatchOutcome::FocusWindow(dir)
        );
    }

    let cz = dispatch(&mut engine, "<C-z>", &ctx);
    assert_eq!(cz, vec![Action::Suspend]);
    assert_eq!(
        engine.execute_action(cz[0].clone(), &mut editor).unwrap(),
        DispatchOutcome::Suspend
    );
}

#[test]
fn pending_timeout_lifecycle_and_on_timeout_flush() {
    let mut engine = ModalEngine::new();
    let ctx = ScopeContext::new(BufferId(1));
    engine.set_timeoutlen(Duration::from_millis(250));

    // Idle engine has no pending timeout (0% idle CPU contract)
    assert!(engine.pending_timeout().is_none());

    // Bind `z` and `zz` to verify prefix timeout flush
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Normal),
            "z",
            Action::Custom(CommandId::new("z-short")),
            "short z",
        )
        .unwrap();
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Normal),
            "zz",
            Action::Custom(CommandId::new("z-long")),
            "long zz",
        )
        .unwrap();

    assert_eq!(engine.handle_key(KeyPress::char('z'), &ctx), [] as [_; 0]);
    let rem = engine
        .pending_timeout()
        .expect("pending timeout must be active");
    assert!(rem <= Duration::from_millis(250));

    let flushed = engine.on_timeout();
    assert_eq!(flushed, vec![Action::Custom(CommandId::new("z-short"))]);
    assert!(engine.pending_timeout().is_none());

    // Incomplete `g` prefix clears cleanly on timeout without emitting an action
    assert_eq!(engine.handle_key(KeyPress::char('g'), &ctx), [] as [_; 0]);
    assert!(engine.pending_timeout().is_some());
    assert_eq!(engine.on_timeout(), [] as [_; 0]);
    assert!(engine.pending_timeout().is_none());
}
