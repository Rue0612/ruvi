use std::fs;
use std::path::PathBuf;

use crate::buffer::Buffer;
use crate::coords::{ByteIdx, CharIdx};
use crate::editor::EditorState;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

struct Opened {
    editor: EditorState,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

/// A file that holds `bytes`, open with the option on.
fn open(bytes: &[u8]) -> Opened {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("file.txt");
    fs::write(&path, bytes).expect("writes");
    let mut editor = EditorState::new();
    editor.open_file(&path).expect("opens");
    let mut opened = Opened {
        editor,
        path,
        _dir: dir,
    };
    opened.buffer().options_mut().insert_final_newline = true;
    opened
}

impl Opened {
    fn buffer(&mut self) -> &mut Buffer {
        let id = self.editor.active_buffer_id();
        self.editor.buffer_mut(id).expect("the buffer")
    }

    fn insert(&mut self, at: usize, text: &str) {
        let edit = Edit::new(ByteIdx(at), ByteIdx(at), text);
        let changes = ChangeSet::single(edit, self.buffer().rope()).expect("valid");
        let cursor = Some(CharIdx(at));
        let tx = Transaction::new(changes, cursor, cursor, None, TxOrigin::User);
        self.editor.commit_active(tx).expect("commits");
    }

    /// Saves, and gives what the file holds.
    fn save(&mut self) -> String {
        self.editor.save_active(None, false).expect("saves");
        assert!(!self.buffer().is_dirty());
        String::from_utf8_lossy(&fs::read(&self.path).expect("reads")).into_owned()
    }

    fn text(&mut self) -> String {
        self.buffer().rope().to_string()
    }
}

#[test]
fn a_save_ends_the_last_line_with_the_break_of_the_file() {
    for (before, after) in [
        ("a", "a\n"),
        ("a\n", "a\n"),
        ("a\r\nb", "a\r\nb\r\n"),
        ("\u{feff}a", "\u{feff}a\n"),
        ("\n", "\n"),
        ("", ""),
    ] {
        let mut file = open(before.as_bytes());
        assert_eq!(file.save(), after, "{before:?}");
        // The buffer holds what the file does, so the next save is the same.
        assert_eq!(file.save(), after, "{before:?}");
        assert!(!file.buffer().can_undo(), "{before:?}: there was no edit");
    }
}

#[test]
fn undo_takes_the_break_back_with_the_edit_before_the_save() {
    let mut file = open(b"a");
    file.insert(1, "b");
    assert_eq!(file.save(), "ab\n");
    assert_eq!(file.buffer().undo_depth(), 1);
    let undone = file.editor.undo_active().expect("undoes").expect("a step");
    assert_eq!(undone.cursor, Some(CharIdx(1)));
    assert_eq!(file.text(), "a");
    file.editor.redo_active().expect("redoes");
    assert_eq!(file.text(), "ab\n");
    assert!(!file.buffer().is_dirty());
}

#[test]
fn a_save_keeps_what_can_be_redone() {
    let mut file = open(b"a");
    file.insert(1, "b");
    file.editor.undo_active().expect("undoes");
    assert_eq!(file.save(), "a");
    file.editor.redo_active().expect("redoes");
    assert_eq!(file.text(), "ab");
    assert_eq!(file.save(), "ab\n");
}

#[test]
fn a_file_that_is_not_text_and_the_option_off_change_nothing() {
    let mut file = open(b"a");
    file.buffer().options_mut().insert_final_newline = false;
    assert_eq!(file.save(), "a");

    let mut file = open(b"\0a");
    file.buffer().set_readonly(false);
    assert_eq!(file.save(), "\0a");
}

#[test]
fn a_copy_gets_the_break_and_the_buffer_stays() {
    let mut file = open(b"a");
    let copy = file.path.with_file_name("copy.txt");
    file.editor.save_active(Some(&copy), false).expect("saves");
    assert_eq!(fs::read_to_string(copy).expect("reads"), "a\n");
    assert_eq!(file.text(), "a");
}

/// [`open`], with `trim_trailing_whitespace` on too.
fn open_trimming(bytes: &[u8]) -> Opened {
    let mut opened = open(bytes);
    opened.buffer().options_mut().trim_trailing_whitespace = true;
    opened
}

#[test]
fn a_save_takes_the_blanks_at_the_end_of_lines() {
    for (before, after) in [
        ("a  \n\tb\t \nc", "a\n\tb\nc\n"),
        ("a b\n", "a b\n"),
        ("a\r\nb \r\n", "a\r\nb\r\n"),
        ("a\n  \n\nb\n", "a\n\n\nb\n"),
        ("a\n  ", "a\n"),
        ("a  ", "a\n"),
        // No Unicode space, as in Neovim.
        ("a\u{a0}\n", "a\u{a0}\n"),
        ("", ""),
    ] {
        let mut file = open_trimming(before.as_bytes());
        assert_eq!(file.save(), after, "{before:?}");
        assert_eq!(file.save(), after, "{before:?}");
    }
}

#[test]
fn without_the_option_the_blanks_stay() {
    let mut file = open(b"a  \n");
    assert_eq!(file.save(), "a  \n");
}

#[test]
fn undo_brings_the_blanks_back_with_the_edit_before_the_save() {
    let mut file = open_trimming(b"a  \nb\n");
    file.insert(4, "x");
    assert_eq!(file.save(), "a\nxb\n");
    file.editor.undo_active().expect("undoes");
    assert_eq!(file.text(), "a  \nb\n");
    // While there is something to redo, a save leaves the text as it is.
    assert_eq!(file.save(), "a  \nb\n");
}

#[test]
fn blanks_a_save_took_without_an_edit_come_back_with_undo() {
    let mut file = open_trimming(b"a  \n");
    assert_eq!(file.save(), "a\n");
    file.editor.undo_active().expect("undoes");
    assert_eq!(file.text(), "a  \n");
}
