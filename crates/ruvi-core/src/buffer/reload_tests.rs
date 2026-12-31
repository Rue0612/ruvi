//! Tests for [`super`].

use super::*;
use crate::coords::{BufferPoint, BufferRow};
use proptest::prelude::*;

fn reload(buf: &mut Buffer, text: &str) -> Option<Vec<InputEdit>> {
    buf.replace_from_disk(Buffer::from_text(text), Some(CharIdx(3)))
}

fn row_of(buf: &Buffer, mark: char) -> usize {
    buf.mark(mark).unwrap().row.0
}

#[test]
fn undo_brings_back_the_text_from_before_the_reload() {
    let mut buf = Buffer::from_text("one\ntwo\n");
    let edit = Edit::new(ByteIdx(0), ByteIdx(0), "mine ");
    let changes = ChangeSet::single(edit, buf.rope()).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    buf.commit(tx).unwrap();

    reload(&mut buf, "one\n  two\n").unwrap();
    assert_eq!(buf.rope().to_string(), "one\n  two\n");
    assert!(!buf.is_dirty());

    let undone = buf.undo().unwrap().unwrap();
    assert_eq!(undone.cursor, Some(CharIdx(3)));
    assert_eq!(buf.rope().to_string(), "mine one\ntwo\n");
    assert!(buf.is_dirty(), "the disk has another text");
    buf.undo().unwrap();
    assert_eq!(buf.rope().to_string(), "one\ntwo\n");
    buf.redo().unwrap();
    buf.redo().unwrap();
    assert_eq!(buf.rope().to_string(), "one\n  two\n");
    assert!(!buf.is_dirty());
}

#[test]
fn marks_stay_on_their_line() {
    let mut buf = Buffer::from_text("a\nb\nc\nd\n");
    for (name, row) in [('b', 1), ('d', 3)] {
        buf.set_mark(name, BufferPoint::new(BufferRow(row), 0));
    }
    // `b` and `c` are indented, and a line comes before each half.
    reload(&mut buf, "new\na\n  b\n  c\nnew\nd\n").unwrap();
    assert_eq!((row_of(&buf, 'b'), row_of(&buf, 'd')), (2, 5));
}

#[test]
fn the_same_text_is_no_change() {
    let mut buf = Buffer::from_text("a\n");
    let before = buf.version();
    assert_eq!(reload(&mut buf, "a\n"), Some(Vec::new()));
    assert_eq!((buf.version(), buf.can_undo()), (before, false));
    assert_eq!(buf.reloads(), 1);
}

/// With every line changed, a mark keeps its line number, as in Neovim.
#[test]
fn marks_stay_near_when_everything_changed() {
    let mut buf = Buffer::from_text("a\nb\nc\nd\n");
    buf.set_mark('c', BufferPoint::new(BufferRow(2), 0));
    reload(&mut buf, "1\n2\n3\n4\n5\n6\n").unwrap();
    assert_eq!(row_of(&buf, 'c'), 2);
}

/// What Ruvi doesn't let you edit has no history either.
#[test]
fn a_file_that_became_binary_is_replaced_whole() {
    let mut buf = Buffer::from_text("a\nb\n");
    reload(&mut buf, "a\n").unwrap();
    let mut binary = Buffer::from_text("\0");
    binary.set_binary_guard(true);
    assert_eq!(buf.replace_from_disk(binary, None), None);
    assert!(!buf.can_undo() && buf.binary_guard() && !buf.is_dirty());
}

proptest! {
    #[test]
    fn prop_a_reload_gives_the_new_text_and_undo_the_old(
        old in "([ab ç]{0,3}\r?\n){0,6}[ab]{0,2}",
        new in "([ab ç]{0,3}\r?\n){0,6}[ab]{0,2}",
    ) {
        let mut buf = Buffer::from_text(&old);
        prop_assert!(reload(&mut buf, &new).is_some());
        prop_assert_eq!(buf.rope().to_string(), new);
        buf.undo().unwrap();
        prop_assert_eq!(buf.rope().to_string(), old);
    }
}
