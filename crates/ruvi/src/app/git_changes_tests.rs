use std::path::Path;
use std::sync::Arc;

use ruvi_core::coords::CharIdx;
use ruvi_core::git_signs::compare;
use ruvi_modal::{Mode, VisualKind};

use super::*;

const INDEXED: &str = "one\ntwo\nthree\n";
const TEXT: &str = "ONE\nTWO\nthree\nfour\n";

/// An editor with [`TEXT`] and the marks of its changes from [`INDEXED`].
fn editor() -> EditorState {
    let mut editor = EditorState::new();
    let id = editor.open_text(TEXT, Some(Path::new("/nowhere/f.txt").to_path_buf()));
    let mut marks = compare(INDEXED, TEXT);
    marks.indexed = Some(INDEXED.into());
    editor.set_git_marks(id, marks);
    editor
}

fn run(id: &str, enabled: bool, editor: &mut EditorState, modal: &mut ModalEngine) -> String {
    let mut worker = GitSignsWorker::new(Arc::new(|| {}));
    run_command(id, enabled, editor, modal, &mut worker);
    modal.status_message().unwrap_or_default().to_owned()
}

fn text(editor: &EditorState) -> String {
    editor.active_buffer().rope().to_string()
}

#[test]
fn reset_takes_the_change_at_the_cursor_or_the_selected_lines() {
    let (mut editor, mut modal) = (editor(), ModalEngine::new());
    let told = run(RESET_HUNK, true, &mut editor, &mut modal);
    assert_eq!(told, "1 change reset (u brings it back)");
    assert_eq!(text(&editor), "one\ntwo\nthree\nfour\n");
    modal.execute_action(Action::Undo(1), &mut editor).unwrap();
    assert_eq!(text(&editor), TEXT);

    // Selected upwards, from the second line to the end of the first.
    editor.set_cursor(CharIdx(5));
    let visual = Action::EnterVisual(VisualKind::Char);
    modal.execute_action(visual, &mut editor).unwrap();
    editor.set_cursor(CharIdx(4));
    run(RESET_HUNK, true, &mut editor, &mut modal);
    assert_eq!(text(&editor), "ONE\ntwo\nthree\nfour\n");
    assert_eq!(modal.mode(), Mode::Normal);
}

#[test]
fn nothing_happens_with_the_signs_off_or_in_a_diff() {
    let (mut editor, mut modal) = (editor(), ModalEngine::new());
    for key in KEYS {
        let told = run(key.action, false, &mut editor, &mut modal);
        assert_eq!(told, SIGNS_OFF, "{}", key.action);
        assert_eq!(text(&editor), TEXT);
    }
    editor.set_active_diff(true);
    for key in KEYS {
        let told = run(key.action, true, &mut editor, &mut modal);
        assert_eq!(told, NOT_HERE, "{}", key.action);
        assert_eq!(text(&editor), TEXT);
    }
}

#[test]
fn a_preview_closes_once_its_change_is_gone() {
    let (mut editor, mut modal) = (editor(), ModalEngine::new());
    let shown = |editor: &mut EditorState| {
        let snapshot = editor.render_snapshot("NORMAL", None, None);
        snapshot.cursor_float.is_some()
    };
    run(PREVIEW_HUNK, true, &mut editor, &mut modal);
    assert!(shown(&mut editor));
    run(STAGE_HUNK, true, &mut editor, &mut modal);
    assert!(!shown(&mut editor));
}
