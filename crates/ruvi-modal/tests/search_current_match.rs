#![forbid(unsafe_code)]
//! The current match of a search is the one the cursor is on.

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ModalEngine, ScopeContext};

fn send(modal: &mut ModalEngine, editor: &mut EditorState, key: KeyPress) {
    for action in modal.handle_key(key, &ScopeContext::new(editor.active_buffer_id())) {
        modal.execute_action(action, editor).unwrap();
    }
}

fn send_str(modal: &mut ModalEngine, editor: &mut EditorState, keys: &str) {
    for ch in keys.chars() {
        let code = match ch {
            '\r' => KeyCode::Enter,
            '\x1b' => KeyCode::Esc,
            ch => KeyCode::Char(ch),
        };
        let modifiers = KeyModifiers::NONE;
        send(modal, editor, KeyPress { code, modifiers });
    }
}

/// The current match on the screen, which is also the one a plugin's view gets.
fn current(editor: &EditorState) -> Option<(usize, usize, usize)> {
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let shown = snapshot.windows[0].current_search_match;
    assert_eq!(editor.search_matches().1, shown);
    shown.map(|(row, start, end)| (row.0, start, end))
}

fn searched() -> (EditorState, ModalEngine) {
    let mut editor = EditorState::new();
    editor.open_text("lap one lap\nno match\nx lap\n", None);
    let mut modal = ModalEngine::new();
    send_str(&mut modal, &mut editor, "/lap\r");
    (editor, modal)
}

#[test]
fn it_goes_with_the_cursor_and_not_only_with_n() {
    let (mut editor, mut modal) = searched();
    assert_eq!(current(&editor), Some((0, 8, 11)));
    send_str(&mut modal, &mut editor, "0");
    assert_eq!(current(&editor), Some((0, 0, 3)));
    // Its last letter is still in it; the space after it is not.
    send_str(&mut modal, &mut editor, "ll");
    assert_eq!(current(&editor), Some((0, 0, 3)));
    send_str(&mut modal, &mut editor, "l");
    assert_eq!(current(&editor), None);
    send_str(&mut modal, &mut editor, "n");
    assert_eq!(current(&editor), Some((0, 8, 11)));
    send_str(&mut modal, &mut editor, "j");
    assert_eq!(current(&editor), None);
    send_str(&mut modal, &mut editor, "\x1b");
    send_str(&mut modal, &mut editor, "gg");
    assert_eq!(current(&editor), None, "the highlight is off");
}

#[test]
fn it_is_shown_while_a_search_is_typed() {
    let mut editor = EditorState::new();
    editor.open_text("one\nlap\n", None);
    let mut modal = ModalEngine::new();
    send_str(&mut modal, &mut editor, "/la");
    assert_eq!(current(&editor), Some((1, 0, 2)));
}

#[test]
fn a_substitute_marks_only_the_match_it_asks_about() {
    let (mut editor, mut modal) = searched();
    send_str(&mut modal, &mut editor, "gg:s/lap/leg/g");
    let snapshot = editor.render_snapshot("COMMAND", None, None);
    assert_eq!(
        snapshot.windows[0].search_highlights[&BufferRow(0)].len(),
        2
    );
    assert_eq!(current(&editor), None, "all are replaced");
    send_str(&mut modal, &mut editor, "c\r");
    assert_eq!(current(&editor), Some((0, 0, 3)));
    send_str(&mut modal, &mut editor, "n");
    assert_eq!(current(&editor), Some((0, 8, 11)));
}
