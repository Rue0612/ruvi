use super::*;
use crate::editor::EditorState;
use crate::tx::{Edit, Transaction, TxOrigin};

#[test]
fn a_line_break_ends_a_line_and_starts_none() {
    // text, lines, end of the last line
    for (text, lines, end) in [
        ("", 1, 0),
        ("\n", 1, 0),
        ("\n\n", 2, 1),
        ("a", 1, 1),
        ("a\n", 1, 1),
        ("a\nb", 2, 3),
        ("a\nb\n", 2, 3),
        ("a\nb\n\n", 3, 4),
        ("a\r\nb\r\n", 2, 4),
        ("a\r", 1, 1),
    ] {
        let rope = Rope::from_str(text);
        assert_eq!(line_count(&rope), lines, "{text:?}");
        assert_eq!(text_end(&rope), CharIdx(end), "{text:?}");
        assert_eq!(text_end_byte(&rope), ByteIdx(end), "{text:?}");
    }
    let rope = Rope::from_str("é\n");
    assert_eq!((text_end(&rope).0, text_end_byte(&rope).0), (1, 2));
}

/// `text` after the edits `(start, end, new text)`, in bytes.
fn after(text: &str, edits: &[(usize, usize, &str)]) -> String {
    let mut rope = Rope::from_str(text);
    let edits = edits
        .iter()
        .map(|&(start, end, new)| Edit::new(ByteIdx(start), ByteIdx(end), new))
        .collect();
    let changes = ChangeSet::from_edits(edits, &rope).expect("valid edits");
    for edit in changes.keeping_lines(&rope).edits().iter().rev() {
        rope.remove(rope.byte_to_char(edit.start.0)..rope.byte_to_char(edit.old_end.0));
        rope.insert(rope.byte_to_char(edit.start.0), &edit.replacement);
    }
    rope.to_string()
}

#[test]
fn a_new_empty_last_line_is_a_line() {
    // `o` in a file without a last break, and in an empty one.
    assert_eq!(after("a", &[(1, 1, "\n")]), "a\n\n");
    assert_eq!(after("", &[(0, 0, "\n")]), "\n\n");
    // Emptying the last line.
    assert_eq!(after("a\nb", &[(2, 3, "")]), "a\n\n");
}

#[test]
fn a_last_break_stays() {
    // `:%s/\n/ /` joins every line, and the file still ends with a break.
    assert_eq!(after("a\nb\n", &[(1, 2, " "), (3, 4, " ")]), "a b \n");
    assert_eq!(after("a\nb\n", &[(3, 4, "")]), "a\nb\n");
}

#[test]
fn other_edits_stay_as_they_are() {
    assert_eq!(after("a\nb", &[(3, 3, "c")]), "a\nbc");
    assert_eq!(after("a\nb\n", &[(2, 4, "")]), "a\n");
    assert_eq!(after("a\nb\n", &[(0, 4, "")]), "");
    assert_eq!(after("ab", &[(0, 1, "\n")]), "\nb");
}

#[test]
fn the_cursor_stays_in_the_lines() {
    let mut editor = EditorState::new();
    editor.open_text("a\nb\n", None);
    editor.set_cursor(CharIdx(4));
    assert_eq!(editor.cursor(), CharIdx(3));
    assert_eq!(editor.active_buffer().len_lines(), 2);
    assert_eq!(editor.active_window().display_map().visual_line_count(), 2);
}

#[test]
fn an_edit_by_lines_and_an_edit_of_bytes_differ_at_the_last_break() {
    let without_break = |commit: fn(&mut EditorState, Transaction)| {
        let mut editor = EditorState::new();
        editor.open_text("a\n", None);
        let edit = Edit::new(ByteIdx(1), ByteIdx(2), "");
        let changes = ChangeSet::single(edit, editor.active_buffer().rope()).expect("valid");
        let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
        commit(&mut editor, tx);
        editor.active_buffer().rope().to_string()
    };
    let by_lines = without_break(|editor, tx| {
        editor.commit_active(tx).expect("commits");
    });
    let of_bytes = without_break(|editor, tx| {
        let id = editor.active_buffer_id();
        editor.commit_buffer(id, tx).expect("commits");
    });
    assert_eq!((by_lines.as_str(), of_bytes.as_str()), ("a\n", "a"));
}

#[test]
fn undo_brings_back_a_file_without_a_last_break() {
    let mut editor = EditorState::new();
    editor.open_text("a", None);
    let edit = Edit::new(ByteIdx(1), ByteIdx(1), "\n");
    let changes = ChangeSet::single(edit, editor.active_buffer().rope()).expect("valid");
    let tx = Transaction::new(changes, None, Some(CharIdx(2)), None, TxOrigin::User);
    editor.commit_active(tx).expect("commits");
    assert_eq!(editor.cursor_row_byte_col().0.0, 1);
    editor.undo_active().expect("undoes");
    assert_eq!(editor.active_buffer().rope().to_string(), "a");
}
