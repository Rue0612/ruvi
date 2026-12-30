use super::*;
use crate::coords::ByteIdx;

const TEXT: &str = "one\n  two\nthree\nfour\n";

/// Row and column after an undo that replaces `start..end` of [`TEXT`], when
/// the change found the cursor at `found` of the text it leaves.
fn after(found: usize, start: usize, end: usize, new: &str) -> (usize, usize) {
    let text = Rope::from_str(TEXT);
    let edit = Edit::new(ByteIdx(start), ByteIdx(end), new);
    let changes = ChangeSet::from_sorted_edits(vec![edit]).unwrap();
    let mut now = TEXT.to_owned();
    now.replace_range(start..end, new);
    let now = Rope::from_str(&now);
    let cursor = cursor_after(CharIdx(found), &now, &[(text, changes)], &now).0;
    let row = now.char_to_line(cursor);
    (row, cursor - now.line_to_char(row))
}

#[test]
fn the_cursor_goes_where_the_change_found_it() {
    assert_eq!(after(2, 0, 1, "O"), (0, 2), "same row");
    assert_eq!(after(2, 4, 4, "new\n"), (0, 2), "the row below");
    assert_eq!(after(2, 3, 3, "\nnew"), (0, 2), "the same, from the break");
    assert_eq!(after(1, 0, 21, "a\nb\nc\nd\n"), (0, 1), "the whole text");
}

#[test]
fn a_change_far_from_the_cursor_takes_it_to_its_first_row() {
    assert_eq!(after(0, 16, 20, "4"), (3, 0), "below");
    assert_eq!(after(0, 16, 16, "new\n"), (3, 0), "a row put back");
    assert_eq!(after(17, 0, 1, "O"), (0, 0), "above");
    let first_text = after(17, 4, 10, "  2\n");
    assert_eq!(first_text, (1, 2), "at the first text of the row");
}

#[test]
fn no_change_leaves_the_cursor_where_it_was_found() {
    let text = Rope::from_str(TEXT);
    assert_eq!(cursor_after(CharIdx(5), &text, &[], &text), CharIdx(5));
    let end = cursor_after(CharIdx(99), &text, &[], &text);
    assert_eq!(end, CharIdx(20), "past the end");
}
