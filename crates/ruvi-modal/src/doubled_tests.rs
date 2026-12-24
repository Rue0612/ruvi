use ruvi_core::editor::BufferId;

use crate::*;

fn engine_with_local_yy() -> (ModalEngine, ScopeContext) {
    let mut engine = ModalEngine::new();
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::ModeFiletype {
                mode: Mode::Normal,
                filetype: "list".into(),
            },
            "yy",
            Action::Custom(CommandId::new("list.copy")),
            "Copy",
        )
        .unwrap();
    let ctx = ScopeContext::new(BufferId(1)).with_filetype("list");
    (engine, ctx)
}

#[test]
fn a_filetypes_doubled_operator_key_waits_for_its_second_key() {
    let (mut engine, ctx) = engine_with_local_yy();
    assert_eq!(engine.handle_key(KeyPress::char('y'), &ctx), [] as [_; 0]);
    assert!(engine.pending_timeout().is_none(), "no timeout: a slow yy");
    assert_eq!(
        engine.handle_key(KeyPress::char('y'), &ctx),
        vec![Action::Custom(CommandId::new("list.copy"))]
    );
}

#[test]
fn elsewhere_the_operator_key_still_times_out() {
    let (mut engine, _) = engine_with_local_yy();
    let ctx = ScopeContext::new(BufferId(1)).with_filetype("rust");
    let _ = engine.handle_key(KeyPress::char('y'), &ctx);
    assert_eq!(engine.mode(), Mode::OperatorPending);
}
