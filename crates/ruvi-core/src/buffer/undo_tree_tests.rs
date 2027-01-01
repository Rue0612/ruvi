use super::*;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

fn add(buffer: &mut Buffer, text: &str) {
    let end = ByteIdx(buffer.len_bytes());
    let changes = ChangeSet::from_sorted_edits(vec![Edit::new(end, end, text)]).unwrap();
    buffer
        .commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

fn go(buffer: &mut Buffer, number: u64) -> String {
    while let Some(step) = buffer.step_to_change(number) {
        match step {
            UndoStep::Undo => buffer.undo().unwrap(),
            UndoStep::Redo => buffer.redo().unwrap(),
        };
    }
    buffer.rope().to_string()
}

/// The texts "", "a", "ab", "ac", "acd", "ace" and "f", by change number.
const TEXTS: [&str; 7] = ["", "a", "ab", "ac", "acd", "ace", "f"];

fn branched() -> Buffer {
    let mut buffer = Buffer::from_text("");
    let undo = |buffer: &mut Buffer, times| {
        for _ in 0..times {
            buffer.undo().unwrap();
        }
    };
    add(&mut buffer, "a");
    add(&mut buffer, "b");
    undo(&mut buffer, 1);
    add(&mut buffer, "c");
    add(&mut buffer, "d");
    undo(&mut buffer, 1);
    add(&mut buffer, "e");
    undo(&mut buffer, 3);
    add(&mut buffer, "f");
    buffer
}

#[test]
fn every_text_leads_to_every_other() {
    let mut buffer = branched();
    for (from, start) in (0..).zip(TEXTS) {
        for (to, end) in (0..).zip(TEXTS) {
            assert_eq!(go(&mut buffer, from), start);
            assert_eq!(go(&mut buffer, to), end, "{from} to {to}");
            assert_eq!(buffer.all_changes().count(), TEXTS.len() - 1);
        }
    }
    assert_eq!(buffer.step_to_change(7), None);
}

#[test]
fn redo_follows_the_branch_last_used() {
    let mut buffer = branched();
    go(&mut buffer, 4);
    go(&mut buffer, 0);
    while buffer.redo().unwrap().is_some() {}
    assert_eq!(buffer.rope().to_string(), "acd");
}

#[test]
fn the_saved_text_is_known_when_it_comes_back() {
    let mut buffer = Buffer::from_text("");
    add(&mut buffer, "a");
    buffer.mark_saved();
    let saved = buffer.last_change();
    buffer.undo().unwrap();
    add(&mut buffer, "b");
    assert!(buffer.is_dirty());
    assert_eq!(buffer.holds_change(saved), Some(false));
    // What goes to the disk leaves the other branch out, and its save too.
    let history = buffer.export_undo_history();
    assert_eq!(
        (history.undo_stack.len(), history.saved_state_id),
        (1, None)
    );
    go(&mut buffer, 1);
    assert!(!buffer.is_dirty());
}

#[test]
fn a_history_read_again_counts_its_changes() {
    let mut buffer = branched();
    go(&mut buffer, 3);
    go(&mut buffer, 1);
    let history = buffer.export_undo_history();
    let mut again = Buffer::from_text("a");
    again.restore_undo_history(history).unwrap();
    assert_eq!(
        (again.change_number(), again.newest_change_number()),
        (1, 3)
    );
    assert_eq!(go(&mut again, 3), "ace");
    assert_eq!(go(&mut again, 2), "ac");
    assert_eq!(go(&mut again, 0), "");
}
