use super::*;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin, UndoGroupId};

fn insert(buffer: &mut Buffer, at: usize, text: &str, group: Option<u64>) {
    let edit = Edit::new(ByteIdx(at), ByteIdx(at), text);
    let changes = ChangeSet::single(edit, buffer.rope()).unwrap();
    let origin = match group {
        Some(_) => TxOrigin::InsertGroup,
        None => TxOrigin::User,
    };
    let tx = Transaction::new(changes, None, None, group.map(UndoGroupId), origin);
    buffer.commit(tx).unwrap();
}

#[test]
fn a_block_is_one_undo_step_and_redoes_whole() {
    let mut buffer = Buffer::from_text("x");
    insert(&mut buffer, 0, "before ", None);
    assert!(buffer.begin_undo_block());
    insert(&mut buffer, 0, "1", None);
    insert(&mut buffer, 0, "2", Some(1));
    insert(&mut buffer, 0, "3", None);
    buffer.end_undo_block();
    insert(&mut buffer, 0, "after ", None);

    buffer.undo().unwrap();
    assert_eq!(buffer.rope().to_string(), "321before x");
    buffer.undo().unwrap();
    assert_eq!(buffer.rope().to_string(), "before x");
    buffer.redo().unwrap();
    assert_eq!(buffer.rope().to_string(), "321before x");
}

#[test]
fn only_the_first_caller_opens_a_block() {
    let mut buffer = Buffer::from_text("x");
    assert!(buffer.begin_undo_block());
    assert!(!buffer.begin_undo_block());
    buffer.end_undo_block();
    assert!(buffer.begin_undo_block());
}

#[test]
fn an_undo_inside_a_block_never_joins_an_older_step() {
    let mut buffer = Buffer::from_text("x");
    insert(&mut buffer, 0, "old ", None);
    buffer.begin_undo_block();
    insert(&mut buffer, 0, "1", None);
    buffer.undo().unwrap();
    insert(&mut buffer, 0, "2", None);
    buffer.end_undo_block();
    buffer.undo().unwrap();
    assert_eq!(buffer.rope().to_string(), "old x");
}

#[test]
fn saving_inside_a_block_leaves_the_undone_text_unsaved() {
    let mut buffer = Buffer::from_text("x");
    buffer.begin_undo_block();
    insert(&mut buffer, 0, "1", None);
    buffer.mark_saved();
    insert(&mut buffer, 0, "2", None);
    buffer.end_undo_block();
    assert!(buffer.is_dirty());
    buffer.undo().unwrap();
    assert!(buffer.is_dirty());
}

#[test]
fn the_edits_of_a_block_are_handed_over_once() {
    let mut buffer = Buffer::from_text("x");
    buffer.begin_undo_block();
    insert(&mut buffer, 0, "a\n", None);
    assert_eq!(buffer.take_undo_block_edits().len(), 1);
    assert_eq!(buffer.take_undo_block_edits(), []);
    buffer.undo().unwrap();
    assert_eq!(buffer.take_undo_block_edits().len(), 1, "an undo too");
}
