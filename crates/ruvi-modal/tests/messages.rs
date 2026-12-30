#![forbid(unsafe_code)]
//! `:messages` keeps every message the command line showed, and
//! `:messages clear` empties that history (Vim's message history).

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{
    Action, DispatchOutcome, ExCommand, KeySequence, ModalEngine, ScopeContext, parse_ex_command,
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

#[test]
fn ex_edit_surfaces_guard_warning_and_blocks_force_write_on_truncated_file() {
    use ruvi_core::io::{IoError, MAX_NORMAL_FILE_BYTES};
    use ruvi_modal::{Action, ModalError};

    let dir = std::env::temp_dir().join(format!("ruvi-trunc-msg-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let big_path = dir.join("huge.log");
    let limit = usize::try_from(MAX_NORMAL_FILE_BYTES).unwrap();
    let original = vec![b'x'; limit + 64];
    std::fs::write(&big_path, &original).unwrap();

    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.set_viewport(80, 20);

    engine
        .execute_action(
            Action::RunEx(ExCommand::Edit(Some(
                big_path.to_string_lossy().into_owned(),
            ))),
            &mut editor,
        )
        .unwrap();

    let warning = engine.status_message().expect("guard warning shown");
    assert!(warning.contains("truncated at 10 MiB"), "{warning}");
    assert!(warning.contains(":w <path>"), "{warning}");

    let err = engine
        .execute_action(Action::RunEx(ExCommand::ForceWrite(None)), &mut editor)
        .unwrap_err();
    assert!(matches!(err, ModalError::Io(IoError::TruncatedBuffer(_))));
    assert_eq!(std::fs::read(&big_path).unwrap(), original);

    let new_path = dir.join("copy.log");
    engine
        .execute_action(
            Action::RunEx(ExCommand::Write(Some(
                new_path.to_string_lossy().into_owned(),
            ))),
            &mut editor,
        )
        .unwrap();
    // A copy: the buffer stays on the big file, still cut short.
    assert!(editor.active_buffer().truncated());
    assert_eq!(editor.active_buffer().path(), Some(&big_path));
    assert_eq!(std::fs::read(&new_path).unwrap().len(), limit);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `:ls` has a row for each file, however wide the screen is.
#[test]
fn ls_shows_one_file_on_each_row() {
    let mut engine = ModalEngine::new();
    let mut editor = EditorState::new();
    editor.open_text("aaa\n", None);
    editor.open_text("bbb\n", None);
    engine
        .execute_action(Action::RunEx(ExCommand::BufList), &mut editor)
        .unwrap();
    let shown = engine.status_message().expect("the list");
    let rows: Vec<_> = shown.lines().collect();
    assert_eq!(rows.len(), editor.listed_buffer_ids().count(), "{shown}");
    assert!(
        rows.iter().all(|row| row.ends_with("\"[No Name]\"")),
        "{shown}"
    );
}
