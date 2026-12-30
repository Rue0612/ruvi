use ropey::Rope;

use super::*;
use crate::coords::ByteIdx;
use crate::tx::Edit;

const TEXT: &str = "one\ntwo\nthree\nfour\n";

/// The rows left after a breakpoint on each of `rows` of [`TEXT`] follows
/// one edit.
fn follow(rows: &[usize], start: usize, old_end: usize, new: &str) -> Vec<usize> {
    let mut points = Breakpoints::default();
    for &row in rows {
        points.set(row, Breakpoint::default());
    }
    let edit = Edit::new(ByteIdx(start), ByteIdx(old_end), new);
    let changes = ChangeSet::from_sorted_edits(vec![edit]).unwrap();
    points.follow(&changes, &Rope::from_str(TEXT));
    points.iter().map(|(row, _)| row).collect()
}

#[test]
fn a_breakpoint_moves_with_its_line() {
    assert_eq!(follow(&[2], 0, 0, "zero\n"), [3], "a line above");
    assert_eq!(follow(&[2], 8, 8, "\n"), [3], "a new line at its start");
    assert_eq!(follow(&[2], 13, 13, "\nmore"), [2], "a new line at its end");
    assert_eq!(follow(&[2], 0, 4, ""), [1], "a line above deleted");
    assert_eq!(follow(&[2], 14, 19, ""), [2], "a line below deleted");
    assert_eq!(follow(&[2], 7, 8, " "), [1], "joined to the line above");
}

#[test]
fn a_breakpoint_goes_with_its_deleted_line() {
    assert_eq!(follow(&[1], 4, 8, ""), Vec::<usize>::new());
    assert_eq!(follow(&[3], 13, 18, ""), Vec::<usize>::new(), "last line");
    assert_eq!(
        follow(&[1], 4, 7, ""),
        [1],
        "the line is empty, still there"
    );
}

#[test]
fn replaced_lines_keep_their_breakpoints_in_place() {
    assert_eq!(follow(&[0, 2], 0, 19, "1\n2\n3\n4\n"), [0, 2], "formatted");
    assert_eq!(
        follow(&[1, 3], 0, 19, "1\n2"),
        [1],
        "fewer lines than before"
    );
}

#[test]
fn what_a_breakpoint_does_shows_in_its_kind() {
    let mut point = Breakpoint::default();
    assert_eq!(point.kind(), BreakpointKind::Plain);
    point.hits = Some("5".to_owned());
    assert_eq!(point.kind(), BreakpointKind::Conditional);
    point.message = Some("i={i}".to_owned());
    assert_eq!(point.kind(), BreakpointKind::Log);
}

#[test]
fn hits_are_a_number_with_an_operator_and_never_an_expression() {
    for good in ["5", " >= 5 ", "%5", "> 10", "<=3", "== 2", "<4"] {
        assert!(is_hit_count(good), "{good}");
    }
    for bad in ["", ">=", "five", "5 + 5", "= 5", "-1", "5; f()", "٥"] {
        assert!(!is_hit_count(bad), "{bad}");
    }
}
