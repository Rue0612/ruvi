#![forbid(unsafe_code)]
//! `:messages` keeps every message the command line showed, and
//! `:messages clear` empties that history (Vim's message history).

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{
    DispatchOutcome, ExCommand, KeySequence, ModalEngine, ScopeContext, parse_ex_command,
};

/// Feeds `keys` to a fresh engine and returns it with the last dispatch outcome.
fn run(keys: &str) -> (ModalEngine, Option<DispatchOutcome>) {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("aaa\nbbb\n", None);
    editor.set_viewport(40, 10);
    let ctx = ScopeContext::new(BufferId(1));
    let mut last = None;
    for &kp in KeySequence::parse(keys).expect("keys").as_slice() {
        for action in engine.handle_key(kp, &ctx) {
            last = engine.execute_action(action, &mut editor).ok();
        }
    }
    (engine, last)
}

fn history(engine: &ModalEngine) -> Vec<&str> {
    engine.message_history().collect()
}

#[test]
fn parses_messages_and_its_abbreviation_and_clear() {
    assert_eq!(
        parse_ex_command(":messages").unwrap(),
        ExCommand::Messages(false)
    );
    assert_eq!(
        parse_ex_command(":mes").unwrap(),
        ExCommand::Messages(false)
    );
    assert_eq!(
        parse_ex_command(":mes clear").unwrap(),
        ExCommand::Messages(true)
    );
    assert!(parse_ex_command(":messages junk").is_err());
}

/// Each message enters the history once, in order, even after the command
/// line moved on; `:messages` itself asks the host to show it.
#[test]
fn shown_messages_are_recorded_once_in_order() {
    let (engine, outcome) = run("]d:nosuchcommand<CR>:messages<CR>");
    let recorded = history(&engine);
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert_eq!(recorded[0], "No diagnostics found");
    assert!(recorded[1].contains("nosuchcommand"), "{recorded:?}");
    assert_eq!(outcome, Some(DispatchOutcome::OpenMessages));
}

/// The host API records too: plugin notifications and host errors go through it.
#[test]
fn set_status_message_records_and_none_only_clears_the_line() {
    let mut engine = ModalEngine::new();
    engine.set_status_message(Some("plugin: hello".to_owned()));
    engine.set_status_message(None);
    assert_eq!(engine.status_message(), None);
    assert_eq!(history(&engine), ["plugin: hello"]);
}

#[test]
fn messages_clear_empties_the_history() {
    let (engine, outcome) = run("]d:messages clear<CR>");
    assert_eq!(history(&engine), [] as [&str; 0]);
    assert_eq!(outcome, Some(DispatchOutcome::Continue));
}
