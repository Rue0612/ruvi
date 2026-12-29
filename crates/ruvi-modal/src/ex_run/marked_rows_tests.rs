use ruvi_core::buffer::Buffer;
use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use super::*;

/// The lines still marked after `(start, end, text)` is applied to ten lines
/// `0` to `9`, all marked.
fn left(start: usize, end: usize, text: &str) -> Vec<String> {
    let mut buffer = Buffer::from_text("0\n1\n2\n3\n4\n5\n6\n7\n8\n9");
    let mut marked = MarkedRows::new((0..10).collect());
    let edit = Edit::new(ByteIdx(start), ByteIdx(end), text);
    let changes = ChangeSet::single(edit, buffer.rope()).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    for edit in buffer.commit(tx).unwrap() {
        marked.follow(&edit);
    }
    std::iter::from_fn(|| marked.next())
        .map(|row| buffer.rope().line(row).to_string().trim_end().to_owned())
        .collect()
}

fn lines(range: std::ops::Range<usize>) -> Vec<String> {
    range.map(|n| n.to_string()).collect()
}

#[test]
fn deleting_lines_drops_only_their_marks() {
    let mut want = lines(0..2);
    want.extend(lines(4..10));
    assert_eq!(left(4, 8, ""), want, "in the middle");
    assert_eq!(left(0, 4, ""), lines(2..10), "at the top");
    assert_eq!(left(15, 19, ""), lines(0..8), "at the end");
}

#[test]
fn new_lines_move_the_marks_below_them() {
    assert_eq!(left(0, 0, "x\n"), lines(0..10), "at the top");
    assert_eq!(left(4, 4, "x\ny\n"), lines(0..10), "above a line");
    assert_eq!(left(5, 5, "\nx"), lines(0..10), "below a line");
    assert_eq!(left(19, 19, "\nx"), lines(0..10), "at the end");
}

#[test]
fn joining_lines_drops_the_one_that_is_gone() {
    let got = left(5, 6, " ");
    assert_eq!(got.len(), 9);
    assert_eq!(got[2], "2 3");
    assert_eq!(got[3], "4");
}

#[test]
fn a_change_inside_a_line_moves_nothing() {
    assert_eq!(left(4, 5, "two").len(), 10);
}
