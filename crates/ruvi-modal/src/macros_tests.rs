use ruvi_core::editor::BufferId;

use crate::*;

fn accept_hunk() -> Action {
    Action::Custom(CommandId::new("review.accept_hunk"))
}

fn press(engine: &mut ModalEngine, keys: &str) -> Vec<Action> {
    let ctx = ScopeContext::new(BufferId(1));
    let keys = KeySequence::parse(keys).unwrap();
    let keys = keys.as_slice().iter();
    keys.flat_map(|&key| engine.handle_key(key, &ctx)).collect()
}

fn engine_with_a_leader_key() -> ModalEngine {
    let mut engine = ModalEngine::new();
    engine
        .registry_mut()
        .bind_notation(
            KeyScope::Global(Mode::Normal),
            "<Space>hah",
            accept_hunk(),
            "Accept hunk",
        )
        .unwrap();
    engine
}

/// `q` closes many windows. One more `q`, after the window is gone, took the
/// `<Space>` of the next shortcut, and `hah` then wrote in the file.
#[test]
fn a_stray_q_does_not_break_the_next_shortcut() {
    let mut engine = engine_with_a_leader_key();
    assert_eq!(press(&mut engine, "q<Space>hah"), [accept_hunk()]);
}

#[test]
fn after_a_stray_q_a_key_that_names_no_register_does_its_own_work() {
    for key in ["$", "<C-d>", "]c"] {
        let alone = press(&mut ModalEngine::new(), key);
        assert_ne!(alone, [], "{key}");
        assert_eq!(press(&mut ModalEngine::new(), &format!("q{key}")), alone);
    }
}

#[test]
fn a_register_still_records_and_esc_still_cancels() {
    for reg in ['a', 'A', '0'] {
        let actions = press(&mut ModalEngine::new(), &format!("q{reg}"));
        assert_eq!(actions, [Action::StartMacroRecord(reg)]);
    }
    let mut engine = engine_with_a_leader_key();
    assert_eq!(press(&mut engine, "q<Esc>"), []);
    assert_eq!(press(&mut engine, "<Space>hah"), [accept_hunk()]);
}
