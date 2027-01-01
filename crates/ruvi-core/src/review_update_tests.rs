use std::path::PathBuf;

use super::*;
use crate::review::DiffSide;
use HunkDecision::{Accepted, Pending, Rejected};

const BEFORE: &str = "a\nb\nc\nd\ne\nf\ng\n";
const AFTER: &str = "A\nb\nc\nD\ne\nf\nG\n";

fn file(before: &str, after: &str) -> ReviewFile {
    ReviewFile::from_texts(PathBuf::from("x.rs"), None, None, before, after)
}

fn decisions(file: &ReviewFile) -> Vec<HunkDecision> {
    file.hunks.iter().map(|h| h.decision).collect()
}

/// The accepted review put a line at the top and changed `d` too: what still
/// does the same keeps its answer, on its new lines, and the rest waits.
#[test]
fn a_hunk_that_does_the_same_keeps_its_decision() {
    let mut old = file(BEFORE, AFTER);
    old.hunks[0].decision = Accepted;
    old.hunks[1].decision = Accepted;
    old.hunks[2].decision = Rejected;
    old.reasons.insert((6, 1), "no".to_owned());

    let mut new = file("top\na\nb\nc\nd2\ne\nf\ng\n", "top\nA\nb\nc\nD\ne\nf\nG\n");
    let same = new.take_over(&old);
    assert_eq!(decisions(&new), [Accepted, Pending, Rejected]);
    assert_eq!(new.reasons.get(&(7, 1)).map(String::as_str), Some("no"));
    assert_eq!(new.reasons.len(), 1);
    let mut same = same;
    same.sort_unstable();
    assert_eq!(same, [((0, 1), (1, 1)), ((6, 1), (7, 1))]);
}

/// Two hunks do the same and one is gone: neither keeps its answer.
#[test]
fn equal_hunks_wait_again_when_one_is_gone() {
    let mut old = file("x\nm\nx\n", "y\nm\ny\n");
    old.hunks[0].decision = Accepted;
    let mut both = file("top\nx\nm\nx\n", "top\ny\nm\ny\n");
    both.take_over(&old);
    assert_eq!(decisions(&both), [Accepted, Pending]);
    let mut one = file("y\nm\nx\n", "y\nm\ny\n");
    one.take_over(&old);
    assert_eq!(decisions(&one), [Pending]);
}

/// An answer is for the place the user read it in: the same line added, or
/// taken out, elsewhere in the file waits for them.
#[test]
fn the_same_change_elsewhere_waits_again() {
    let base = "a\n}\nb\n}\n";
    let cases = [
        ("a\nx\n}\nb\n}\n", "a\n}\nb\nx\n}\n"),
        ("a\nb\n}\n", "a\n}\nb\n"),
    ];
    for (first, second) in cases {
        for decision in [Accepted, Rejected] {
            let mut old = file(base, first);
            old.decide(0, decision, Some("why".to_owned()));
            let mut moved = file(base, second);
            assert_eq!(moved.take_over(&old), []);
            assert_eq!(decisions(&moved), [Pending]);
            assert!(moved.reasons.is_empty());

            let mut still = file(base, first);
            still.take_over(&old);
            assert_eq!(decisions(&still), [decision]);
        }
    }
}

/// The place follows the user's file: lines that came or went around it, also
/// right beside it, and other changes of the same proposal, ask nothing again.
#[test]
fn a_place_follows_the_file() {
    let mut old = file("a\nb\nc\n", "a\nx\nb\nc\n");
    old.hunks[0].decision = Accepted;
    let kept = |before, after, expected: &[HunkDecision]| {
        let mut new = file(before, after);
        new.take_over(&old);
        assert_eq!(decisions(&new), expected, "{before:?}");
    };
    kept("0\n1\na\nb\n", "0\n1\na\nx\nb\n", &[Accepted]);
    kept("b\nc\n", "x\nb\nc\n", &[Accepted]);
    kept("a\nB\nc\n", "a\nx\nB\nc\n", &[Accepted]);
    // Lines came right where `x` goes: it can be on either side of them.
    kept("a\n1\n2\nb\nc\n", "a\nx\n1\n2\nb\nc\n", &[Accepted]);
    kept("a\n1\n2\nb\nc\n", "a\n1\n2\nx\nb\nc\n", &[Accepted]);
    kept("a\n1\n2\nb\nc\n", "a\n1\nx\n2\nb\nc\n", &[Pending]);
    // The agent also changes other lines, above and below.
    kept(
        "a\nb\nc\n",
        "0\na\nx\nb\nC\n",
        &[Pending, Accepted, Pending],
    );
}

/// Lines added between the ones a change takes out are not what it was.
#[test]
fn lines_between_those_of_a_change_wait_again() {
    let mut old = file("a\nb\nc\n", "c\n");
    old.hunks[0].decision = Accepted;
    let mut new = file("a\nnew\nb\nc\n", "c\n");
    new.take_over(&old);
    assert_eq!(decisions(&new), [Pending]);
}

/// The last line without a new line is not the same as with one.
#[test]
fn the_end_of_the_file_counts() {
    let mut old = file("a\nb\n", "a\nB\n");
    old.hunks[0].decision = Accepted;
    let mut new = file("a\nb\n", "a\nB");
    new.take_over(&old);
    assert_eq!(decisions(&new), [Pending]);
}

/// The user's edits move to the new proposal, next to its own changes.
#[test]
fn the_users_edits_stay() {
    let mut old = file(BEFORE, AFTER);
    old.set_after_text("A mine\nb\nc\nD\ne\nf\nG\n");
    old.hunks[0].decision = Accepted;
    let mut new = file("a\nb\nc\nd\ne\nf2\ng\n", "A\nb\nc\nD\ne\nf2\nG\n");
    new.take_over(&old);
    assert_eq!(new.after_text(), "A mine\nb\nc\nD\ne\nf2\nG\n");
    assert_eq!(decisions(&new), [Accepted, Pending, Pending]);

    // And once more, from a review that already took them over.
    let mut next = file("a\nb\nc\nd\ne\nf3\ng\n", "A\nb\nc\nD\ne\nf3\nG\n");
    next.take_over(&new);
    assert_eq!(next.after_text(), "A mine\nb\nc\nD\ne\nf3\nG\n");
    assert_eq!(decisions(&next), [Accepted, Pending, Pending]);
}

/// Both changed one line: the user's text stays, and waits for an answer.
#[test]
fn on_the_same_line_the_users_text_stays_and_waits() {
    let mut old = file("a\nb\n", "A\nb\n");
    old.set_after_text("mine\nb\n");
    old.hunks[0].decision = Accepted;
    let mut new = file("a2\nb\n", "A2\nb\n");
    new.take_over(&old);
    assert_eq!(new.after_text(), "mine\nb\n");
    assert_eq!(decisions(&new), [Pending]);
}

/// Lines the new proposal adds right next to the user's edit are not lost:
/// they can be code the user just accepted.
#[test]
fn lines_added_next_to_an_edit_stay() {
    assert_eq!(
        with_edits("a\nb\n", "mine\nb\n", "top\na\nb\n"),
        "top\nmine\nb\n"
    );
    assert_eq!(
        with_edits("a\nb\n", "mine\nb\n", "a\nmid\nb\n"),
        "mine\nmid\nb\n"
    );
    assert_eq!(
        with_edits("a\nb\n", "a\nmine\nb\n", "a\nnew\nb\n"),
        "a\nnew\nmine\nb\n"
    );
    assert_eq!(with_edits("a\nb\n", "mine\nb\n", "a\nB\n"), "mine\nB\n");
}

/// Lines added and removed at the ends, with and without a last new line.
#[test]
fn edits_at_the_ends_of_the_file() {
    assert_eq!(
        with_edits("a\nb\n", "0\na\nb\n", "a\nb\nc\n"),
        "0\na\nb\nc\n"
    );
    assert_eq!(
        with_edits("a\nb\nc", "a\nb\nc\nd", "z\na\nb\nc"),
        "z\na\nb\nc\nd"
    );
    assert_eq!(with_edits("a\nb\n", "", "a\nb\nc\n"), "c\n");
    assert_eq!(with_edits("", "mine\n", ""), "mine\n");
}

/// Lines of either side find the hunks they touch; a hunk with no line on
/// that side counts as the row it sits before.
#[test]
fn lines_find_their_hunks_on_either_side() {
    let file = file(BEFORE, "A\nb\nc\ne\nf\nG\n");
    let new = |first, last| file.hunks_on(DiffSide::Proposed, first, last);
    assert_eq!(new(0, 0), [0]);
    assert_eq!(new(1, 2), Vec::<usize>::new());
    assert_eq!(new(3, 5), [1, 2]);
    assert_eq!(file.hunks_on(DiffSide::Base, 3, 3), [1]);
    assert_eq!(file.hunks_on(DiffSide::Base, 0, 6), [0, 1, 2]);
}

/// A decision takes its reason with it.
#[test]
fn a_new_decision_drops_the_old_reason() {
    let mut file = file(BEFORE, AFTER);
    file.decide(1, Rejected, Some("no".to_owned()));
    assert_eq!(decisions(&file), [Pending, Rejected, Pending]);
    assert_eq!(file.reasons.len(), 1);
    file.decide(1, Accepted, None);
    assert_eq!(decisions(&file), [Pending, Accepted, Pending]);
    assert!(file.reasons.is_empty());
    file.decide(9, Accepted, None);
}
