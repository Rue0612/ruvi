//! The expected steps are what Neovim did with changes at the same times.

use super::*;
use crate::buffer::UndoStep;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

fn add(buffer: &mut Buffer, text: &str) {
    let end = ByteIdx(buffer.len_bytes());
    let changes = ChangeSet::from_sorted_edits(vec![Edit::new(end, end, text)]).unwrap();
    buffer
        .commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

/// Four changes, made at the seconds 100, 100, 103 and 105.
fn timed() -> Buffer {
    let mut buffer = Buffer::from_text("");
    for (text, made) in [("1", 100), ("2", 100), ("3", 103), ("4", 105)] {
        add(&mut buffer, text);
        buffer.undo_stack.last_mut().unwrap().made = Some(made);
        buffer.states.now = made + 1;
    }
    buffer
}

fn go(buffer: &mut Buffer, back: bool, distance: StateDistance) -> String {
    let number = buffer.change_at(back, distance);
    while let Some(step) = number.and_then(|number| buffer.step_to_change(number)) {
        match step {
            UndoStep::Undo => buffer.undo().unwrap(),
            UndoStep::Redo => buffer.redo().unwrap(),
        };
    }
    buffer.rope().to_string()
}

#[test]
fn seconds_lead_to_the_change_closest_in_time() {
    use StateDistance::Seconds;
    let mut buffer = timed();
    for (back, secs, text) in [
        (true, 1, "123"),
        (true, 1, "12"),
        (false, 1, "123"),
        (false, 1, "1234"),
        (true, 2, "12"),
        (false, 60, "1234"),
        (true, 4, ""),
        (false, 1, "12"),
        (false, 2, "123"),
        (false, 3, "1234"),
        (true, 3600, ""),
        (false, 4, "123"),
        (false, 0, "123"),
        (true, 0, "123"),
    ] {
        assert_eq!(go(&mut buffer, back, Seconds(secs)), text, "{back} {secs}");
    }
}

#[test]
fn saves_lead_to_the_states_of_the_file() {
    use StateDistance::{Changes, Saves};
    let mut buffer = Buffer::from_text("");
    add(&mut buffer, "a");
    buffer.mark_saved();
    add(&mut buffer, "b");
    add(&mut buffer, "c");
    buffer.mark_saved();
    add(&mut buffer, "d");
    for (back, distance, text) in [
        (true, Saves(1), "abc"),
        (true, Saves(1), "a"),
        (true, Saves(1), ""),
        (false, Saves(1), "a"),
        (false, Saves(1), "abc"),
        (false, Saves(1), "abcd"),
        (true, Saves(2), "a"),
        (false, Changes(1), "ab"),
        (true, Saves(1), "a"),
        (false, Saves(9), "abcd"),
        (true, Changes(3), "a"),
        (true, Changes(9), ""),
    ] {
        assert_eq!(go(&mut buffer, back, distance), text, "{back} {distance:?}");
    }
}

/// Without a time they would count as the oldest there are, and `:earlier 1m`
/// would take back everything done before the file was opened.
#[test]
fn changes_read_from_an_undo_file_have_no_time() {
    let old = timed();
    let mut buffer = Buffer::from_text("1234");
    buffer
        .restore_undo_history(old.export_undo_history())
        .unwrap();
    assert_eq!(go(&mut buffer, true, StateDistance::Seconds(60)), "1234");
    add(&mut buffer, "5");
    assert_eq!(go(&mut buffer, true, StateDistance::Seconds(60)), "1234");
}
