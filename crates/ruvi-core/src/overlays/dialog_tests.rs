//! Unit tests for choice dialog reading progress and unified scrolling.

use super::*;

fn yes_no() -> DialogSnapshot {
    DialogSnapshot::new(
        "Trust this folder?",
        vec!["question".into()],
        vec![
            DialogChoice::new("Trust", Some('y')),
            DialogChoice::new("Not now", Some('n')),
        ],
        1,
    )
}

/// A whole question of `lines` lines, or the part from `first`.
fn window(lines: usize, first: usize, visible: usize) -> DialogWindow {
    DialogWindow {
        width: 40,
        lines,
        total: lines,
        first,
        visible,
    }
}

/// Draws `visible` lines of a question of `lines` lines, as a frame does.
fn draw(d: &mut DialogSnapshot, lines: usize, visible: usize) {
    let first = d.first_line(40, lines, visible);
    d.shown(window(lines, first, visible));
}

const ANSWERS: [DialogInput; 3] = [
    DialogInput::Confirm,
    DialogInput::Pick(0),
    DialogInput::Shortcut('y'),
];

fn takes_answers(d: &DialogSnapshot) -> bool {
    let taken = ANSWERS.map(|input| d.clone().input(input) != DialogOutcome::Open);
    assert!(taken.iter().all(|t| *t == taken[0]), "{taken:?}");
    taken[0]
}

#[test]
fn a_question_takes_answers_only_after_its_last_line_was_drawn() {
    let mut d = yes_no();
    assert!(!takes_answers(&d), "nothing was drawn yet");
    draw(&mut d, 5, 3);
    assert!(!takes_answers(&d));
    d.input(DialogInput::Next);
    draw(&mut d, 5, 3);
    assert!(!takes_answers(&d));
    d.input(DialogInput::Next);
    assert!(!takes_answers(&d), "the last line is not on the screen yet");
    draw(&mut d, 5, 3);
    assert!(takes_answers(&d));
    assert_eq!(d.selected, 1, "reading does not move the selection");
    // Going back up keeps it answerable.
    d.input(DialogInput::Prev);
    draw(&mut d, 5, 3);
    assert_eq!(d.first_line(40, 5, 3), 1);
    assert!(takes_answers(&d));
}

/// Regression: a key too many at the end of a long question went from
/// "Keep reviewing" to the yes, and Enter then sent a pull request.
#[test]
fn reading_a_long_question_never_moves_the_selection() {
    for draw_part in [|d: &mut DialogSnapshot| draw(d, 5, 3), draw_unified] {
        let mut d = yes_no();
        draw_part(&mut d);
        for input in [DialogInput::Next, DialogInput::Prev, DialogInput::Next] {
            for _ in 0..13 {
                d.input(input);
                draw_part(&mut d);
                assert_eq!(d.selected, 1, "{input:?}");
            }
        }
        assert_eq!(d.input(DialogInput::Confirm), DialogOutcome::Chosen(1));
    }
}

/// Before its end, the keys that select do nothing: they are not for reading.
#[test]
fn the_keys_that_select_work_at_the_end_of_a_long_question() {
    let mut d = yes_no();
    draw(&mut d, 4, 3);
    d.input(DialogInput::SelectNext);
    draw(&mut d, 4, 3);
    assert_eq!((d.selected, d.first_line(40, 4, 3)), (1, 0));
    d.input(DialogInput::Next);
    draw(&mut d, 4, 3);
    d.input(DialogInput::SelectNext);
    assert_eq!(d.selected, 0);
    d.input(DialogInput::SelectPrev);
    assert_eq!(d.selected, 1);
}

#[test]
fn cancelling_always_works() {
    let mut d = yes_no();
    assert_eq!(d.input(DialogInput::Cancel), DialogOutcome::Chosen(1));
    draw(&mut d, 5, 3);
    assert_eq!(d.input(DialogInput::Cancel), DialogOutcome::Chosen(1));
}

#[test]
fn keys_between_two_frames_never_skip_a_line() {
    let mut d = yes_no();
    draw(&mut d, 20, 2);
    for _ in 0..30 {
        d.input(DialogInput::Next);
    }
    assert_eq!(d.first_line(40, 20, 2), 2);
    assert!(!takes_answers(&d));
}

#[test]
fn a_new_width_starts_the_question_over() {
    let mut d = yes_no();
    draw(&mut d, 5, 3);
    d.input(DialogInput::Next);
    assert_eq!(d.first_line(30, 8, 3), 0);
    d.shown(DialogWindow {
        width: 30,
        ..window(8, 0, 3)
    });
    assert!(!takes_answers(&d));
    // A window that starts after a line nobody saw does not count.
    d.shown(DialogWindow {
        width: 30,
        ..window(8, 5, 3)
    });
    assert!(!takes_answers(&d));
}

#[test]
fn new_selects_clamped_cancel_and_select_overrides_it() {
    let mut d = yes_no();
    assert_eq!(d.selected, 1);
    draw(&mut d, 1, 1);
    assert_eq!(d.input(DialogInput::Confirm), DialogOutcome::Chosen(1));

    let choices = vec![
        DialogChoice::new("One", None),
        DialogChoice::new("Two", None),
    ];
    let clamped = DialogSnapshot::new("Clamped", vec!["q".into()], choices, 99);
    assert_eq!((clamped.cancel, clamped.selected), (1, 1));
    assert_eq!(yes_no().select(0).selected, 0);
}

#[test]
fn moving_wraps_and_confirm_answers_with_the_selection() {
    let mut d = yes_no();
    draw(&mut d, 1, 1);
    assert_eq!(d.selected, 1);
    assert_eq!(d.input(DialogInput::Next), DialogOutcome::Open);
    assert_eq!(d.selected, 0, "wraps forward");
    d.input(DialogInput::Next);
    assert_eq!(d.selected, 1);
    d.input(DialogInput::Prev);
    assert_eq!(d.selected, 0);
    d.input(DialogInput::Prev);
    assert_eq!(d.selected, 1, "wraps backward");
    assert_eq!(d.input(DialogInput::Confirm), DialogOutcome::Chosen(1));
}

#[test]
fn shortcuts_numbers_and_cancel_answer_at_once() {
    let mut d = yes_no();
    draw(&mut d, 1, 1);
    assert_eq!(
        d.input(DialogInput::Shortcut('Y')),
        DialogOutcome::Chosen(0)
    );
    assert_eq!(d.input(DialogInput::Shortcut('x')), DialogOutcome::Open);
    assert_eq!(d.input(DialogInput::Pick(1)), DialogOutcome::Chosen(1));
    assert_eq!(d.input(DialogInput::Pick(7)), DialogOutcome::Open);
    assert_eq!(d.input(DialogInput::Cancel), DialogOutcome::Chosen(1));
    assert_eq!(d.selected, 1, "answering does not move the selection");
}

/// Draws a frame where 5 question lines, a blank one and the 2 answers share
/// a viewport of 3 rows.
fn draw_unified(d: &mut DialogSnapshot) {
    let (lines, total, visible) = (5, 8, 3);
    let first = d.first_row(20, lines, total, visible);
    d.shown(DialogWindow {
        width: 20,
        lines,
        total,
        first,
        visible,
    });
}

/// Regression: the last question line alone used to unlock the answers, so
/// Enter or a shortcut picked one that was never on the screen.
#[test]
fn answers_below_the_question_work_only_after_they_were_drawn() {
    let mut d = yes_no();
    draw_unified(&mut d);
    for _ in 0..2 {
        d.input(DialogInput::Next);
        draw_unified(&mut d);
    }
    assert_eq!(d.first_row(20, 5, 8, 3), 2, "the last question line shows");
    for answer in [
        DialogInput::Confirm,
        DialogInput::Pick(0),
        DialogInput::Shortcut('y'),
    ] {
        assert_eq!(d.input(answer), DialogOutcome::Open, "{answer:?}");
    }
    for _ in 0..3 {
        assert!(!takes_answers(&d));
        d.input(DialogInput::Next);
        draw_unified(&mut d);
    }
    assert!(takes_answers(&d), "both answers were drawn");
    assert_eq!(d.selected, 1, "cancel is selected first");
    d.input(DialogInput::SelectNext);
    draw_unified(&mut d);
    assert_eq!(d.selected, 0);
    assert_eq!(d.input(DialogInput::Confirm), DialogOutcome::Chosen(0));
}

#[test]
fn confirming_an_answer_scrolled_away_only_brings_it_back() {
    let mut d = yes_no();
    for _ in 0..6 {
        draw_unified(&mut d);
        d.input(DialogInput::Next);
    }
    while d.first_row(20, 5, 8, 3) > 0 {
        d.input(DialogInput::Prev);
        draw_unified(&mut d);
    }
    assert_eq!(d.input(DialogInput::Confirm), DialogOutcome::Open);
    draw_unified(&mut d);
    assert_eq!(
        d.input(DialogInput::Confirm),
        DialogOutcome::Chosen(d.selected)
    );
}

/// An early answer does nothing that the question is about, so its letter and
/// a click work at once. `<CR>` is never one of them.
#[test]
fn an_early_answer_needs_no_reading() {
    let mut d = yes_no();
    d.choices.push(DialogChoice::new("Edit", Some('e')).early());
    d.selected = 2;
    draw(&mut d, 5, 3);
    for (input, outcome) in [
        (DialogInput::Shortcut('e'), DialogOutcome::Chosen(2)),
        (DialogInput::Pick(2), DialogOutcome::Chosen(2)),
        (DialogInput::Confirm, DialogOutcome::Open),
        (DialogInput::Shortcut('y'), DialogOutcome::Open),
        (DialogInput::Pick(0), DialogOutcome::Open),
    ] {
        assert_eq!(d.clone().input(input), outcome, "{input:?}");
    }
}
