use std::path::PathBuf;
use std::sync::Arc;

use ruvi_core::editor::BufferId;

use super::super::breakpoints::by_file;
use super::super::run::Hooks;
use super::super::{CONTINUE, screen};
use super::*;
use crate::plugin::PluginHost;

const CANCELLED: DialogResolution = DialogResolution::Cancelled {
    fallback_choice: LEAVE_OFF,
};

/// A plain breakpoint, and two that came back from disk.
fn editor() -> (EditorState, BufferId) {
    let mut editor = EditorState::new();
    editor.open_text("a\nb\nc\n", Some(PathBuf::from("/nowhere/a.rs")));
    let id = editor.active_buffer_id();
    let waiting = Breakpoint {
        waiting: true,
        ..Breakpoint::default()
    };
    let when = Breakpoint {
        condition: Some("b == 3".to_owned()),
        ..waiting.clone()
    };
    let log = Breakpoint {
        message: Some("i={i}".to_owned()),
        ..waiting
    };
    editor.set_breakpoint(id, 0, Some(Breakpoint::default()));
    editor.set_breakpoint(id, 1, Some(when));
    editor.set_breakpoint(id, 2, Some(log));
    (editor, id)
}

/// The lines the debugger gets.
fn sent(editor: &EditorState) -> Vec<u32> {
    let files = by_file(&editor.breakpoints());
    files.values().flatten().map(|point| point.line).collect()
}

#[test]
fn those_that_wait_never_reach_the_debugger_without_a_yes() {
    for (resolution, lines, left) in [
        (DialogResolution::Chosen(TURN_ON), vec![1, 2, 3], 3),
        (DialogResolution::Chosen(LEAVE_OFF), vec![1], 3),
        (CANCELLED, vec![1], 3),
        (DialogResolution::Chosen(DELETE), vec![1], 1),
    ] {
        let (mut editor, _) = editor();
        assert_eq!(sent(&editor), [1]);
        answer(resolution, &mut editor);
        assert_eq!(sent(&editor), lines, "{resolution:?}");
        assert_eq!(editor.breakpoints().len(), left, "{resolution:?}");
    }
}

#[test]
fn the_question_shows_what_would_run_and_starts_on_the_safe_answer() {
    let (editor, _) = editor();
    let dialog = dialog(&editor);
    assert_eq!(dialog.selected, LEAVE_OFF);
    assert_eq!(dialog.cancel, LEAVE_OFF);
    let lines = &dialog.body[1..dialog.body.len() - 1];
    assert_eq!(
        lines,
        ["◆ a.rs:2   stop if b == 3", "◇ a.rs:3   print i={i}"]
    );
}

#[test]
fn starting_waits_for_the_answer_once() {
    let (editor, _) = editor();
    let mut host = PluginHost::new();
    host.register(screen::plugin_spec(Hooks {
        paths: None,
        wake: Arc::new(|| {}),
    }));
    host.load(screen::PLUGIN_NAME);
    let screen = host.get_mut::<DebugScreen>().unwrap();
    screen.command(CONTINUE, &editor);
    assert_eq!(screen.after_saved.take().as_deref(), Some(CONTINUE));
    assert!(screen.run.message.is_none(), "nothing started");
    screen.command(CONTINUE, &editor);
    assert!(screen.after_saved.is_none());
    assert!(screen.run.message.is_some());
}
