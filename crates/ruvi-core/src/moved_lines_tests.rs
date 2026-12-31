//! Tests for [`super`].

use super::*;
use crate::buffer::Buffer;
use crate::coords::{BufferPoint, ByteIdx};
use crate::editor::EditorState;
use crate::quickfix::{DiagSeverity, QuickfixEntry};
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ropey::Rope;

const TEXT: &str = "a\nb\nc\nd\ne\n";

fn tx(rope: &Rope, start: usize, end: usize, text: &str) -> Transaction {
    let edit = Edit::new(ByteIdx(start), ByteIdx(end), text);
    let changes = ChangeSet::single(edit, rope).unwrap();
    Transaction::new(changes, None, None, None, TxOrigin::User)
}

/// Where each line of [`TEXT`] is after bytes `start..end` became `text`.
fn rows(start: usize, end: usize, text: &str) -> [usize; 5] {
    let rope = Rope::from_str(TEXT);
    let edits = tx(&rope, start, end, text).compute_input_edits(&rope);
    let mut rows = [0, 1, 2, 3, 4].map(BufferRow);
    follow_lines(&mut rows, &edits);
    rows.map(|row| row.0)
}

#[test]
fn lines_move_with_what_comes_and_goes_above() {
    assert_eq!(rows(4, 4, "x\ny\n"), [0, 1, 4, 5, 6], "before `c`");
    assert_eq!(rows(3, 3, "\nx"), [0, 1, 3, 4, 5], "below `b`");
    assert_eq!(rows(2, 6, ""), [0, 1, 1, 1, 2], "without `b` and `c`");
    assert_eq!(rows(3, 4, " "), [0, 1, 1, 2, 3], "`b` and `c` joined");
    assert_eq!(rows(5, 5, "\n"), [0, 1, 2, 4, 5], "`c` cut in two");
    assert_eq!(rows(4, 5, "long"), [0, 1, 2, 3, 4], "in one line");
}

/// `<C-o>`, `'A`, `g;` and the error list, through a change, its undo and
/// its redo.
#[test]
fn every_remembered_place_follows_its_line() {
    let mut editor = EditorState::new();
    let id = editor.open_text(TEXT, None);
    let last = editor.active_buffer().rope().line_to_char(4);
    let edit = tx(editor.active_buffer().rope(), last, last, "!");
    editor.commit_active(edit).unwrap();
    editor.set_cursor(crate::coords::CharIdx(last));
    editor.set_mark('A');
    editor.record_jump();
    let error = QuickfixEntry {
        path: "a".into(),
        buffer_id: Some(id),
        row: BufferRow(4),
        col: 0,
        text: String::new(),
        severity: DiagSeverity::Error,
        code: None,
    };
    editor.quickfix_mut().set_entries(vec![error]);
    let places = |editor: &EditorState| {
        [
            editor.active_window().jumplist.entries()[0].row.0,
            editor.global_mark('A').unwrap().row.0,
            editor.active_buffer().changelist().entries()[0].row.0,
            editor.quickfix().entries()[0].row.0,
        ]
    };
    assert_eq!(places(&editor), [4; 4]);
    let edit = tx(editor.active_buffer().rope(), 0, 0, "x\ny\n");
    editor.commit_active(edit).unwrap();
    assert_eq!(places(&editor), [6; 4]);
    editor.undo_active().unwrap();
    assert_eq!(places(&editor), [4; 4]);
    editor.redo_active().unwrap();
    assert_eq!(places(&editor), [6; 4]);
}

/// `gi` goes back to where Insert mode ended.
#[test]
fn the_mark_of_insert_mode_follows_its_line() {
    let mut buf = Buffer::from_text(TEXT);
    buf.set_mark('^', BufferPoint::new(BufferRow(3), 1));
    let row = |buf: &Buffer| buf.mark('^').unwrap().row.0;
    let edit = tx(buf.rope(), 0, 2, "");
    buf.commit(edit).unwrap();
    assert_eq!(row(&buf), 2);
    buf.undo().unwrap();
    assert_eq!(row(&buf), 3);
    buf.redo().unwrap();
    assert_eq!(row(&buf), 2);
}
