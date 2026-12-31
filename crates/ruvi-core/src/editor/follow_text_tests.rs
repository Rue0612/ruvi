//! Tests for [`super`].

use super::super::SplitAxis;
use super::*;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

const LINES: usize = 200;

/// Two windows on the same text of numbered lines. The one that isn't active
/// has its cursor on the third character of line `row`.
fn two_windows(row: usize) -> (EditorState, WindowId) {
    let mut editor = EditorState::new();
    let text: String = (0..LINES).map(|n| format!("line {n}\n")).collect();
    editor.open_text(&text, None);
    let other = editor.active_window_id();
    let at = editor.active_buffer().rope().line_to_char(row) + 2;
    editor.set_cursor(CharIdx(at));
    editor.split_active(SplitAxis::Horizontal, true);
    editor.set_cursor(CharIdx(0));
    assert_ne!(editor.active_window_id(), other);
    (editor, other)
}

fn change(editor: &mut EditorState, start: usize, end: usize, text: &str) {
    let edit = Edit::new(ByteIdx(start), ByteIdx(end), text);
    let changes = ChangeSet::single(edit, editor.active_buffer().rope()).unwrap();
    let after = Some(CharIdx(0));
    let tx = Transaction::new(changes, after, after, None, TxOrigin::User);
    editor.commit_active(tx).unwrap();
}

/// The line and column of the cursor of `window`, and how far below the top
/// of the window it is.
fn place(editor: &EditorState, window: WindowId) -> (String, usize, usize) {
    let win = &editor.windows[&window];
    let buf = &editor.buffers[&win.buffer_id];
    let (row, col) = cursor_row_byte_col_for(win.cursor, buf);
    let above = cursor_visual_row(win, buf) - win.top_visual_row.0;
    (buf.rope().line(row.0).to_string(), col, above)
}

#[test]
fn a_window_stays_on_its_text_while_another_one_changes_it() {
    let (mut editor, other) = two_windows(100);
    let before = place(&editor, other);
    assert_eq!((before.0.as_str(), before.1), ("line 100\n", 2));

    change(&mut editor, 0, 0, "é new\nlines\n");
    assert_eq!(place(&editor, other), before);
    change(&mut editor, 0, "é new\nlines\nline 0\n".len(), "");
    assert_eq!(place(&editor, other), before);
    editor.undo_active().unwrap();
    editor.undo_active().unwrap();
    assert_eq!(place(&editor, other), before);
    editor.redo_active().unwrap();
    assert_eq!(place(&editor, other), before);
}

/// A line that comes right before the cursor doesn't take it, and a deleted
/// one leaves it where the text was.
#[test]
fn changes_at_the_cursor() {
    let (mut editor, other) = two_windows(3);
    let line = editor.active_buffer().rope().line_to_byte(3);
    change(&mut editor, line + 2, line + 2, "xx");
    assert_eq!(place(&editor, other).1, 4);
    change(&mut editor, line, line + "lixxne 3\n".len(), "");
    let (text, col, _) = place(&editor, other);
    assert_eq!((text.as_str(), col), ("line 4\n", 0));
}

/// A program that adds to the end of the text doesn't take the cursor along.
#[test]
fn a_cursor_at_the_end_stays_when_text_is_added_there() {
    let (mut editor, other) = two_windows(3);
    let end = editor.active_buffer().rope().len_chars();
    editor.windows.get_mut(&other).unwrap().cursor = CharIdx(end);
    change(&mut editor, end, end, "more\n");
    assert_eq!(editor.windows[&other].cursor, CharIdx(end));
}

#[test]
fn every_window_stays_on_its_text_when_the_file_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    let (mut editor, other) = two_windows(100);
    let mine = editor.active_window_id();
    let at = editor.active_buffer().rope().line_to_char(50) + 1;
    editor.set_cursor(CharIdx(at));
    editor.save_active(Some(&file), true).unwrap();
    let before = [mine, other].map(|win| place(&editor, win));

    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("// header\n\n{text}")).unwrap();
    let id = editor.active_buffer_id();
    editor.reload_buffer_from_disk(id).unwrap();
    assert_eq!([mine, other].map(|win| place(&editor, win)), before);

    editor.undo_active().unwrap();
    assert_eq!(editor.active_buffer().rope().to_string(), text);
    assert_eq!(place(&editor, mine).0, before[0].0);
    assert_eq!(place(&editor, other), before[1]);
}
