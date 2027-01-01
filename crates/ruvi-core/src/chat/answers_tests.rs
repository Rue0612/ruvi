use super::super::{ChatBlockKind, ChatLayout, ChatLog};
use super::*;

fn choices() -> Vec<DialogChoice> {
    vec![
        DialogChoice::new("Deny", Some('d')),
        DialogChoice::new("Allow this once", None),
    ]
}

/// Each row of the answers: which one, whether it is the first, and its text.
fn rows(width: u16) -> Vec<(usize, bool, String)> {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Permission, "Run?").unwrap();
    log.set_answers(1, choices()).unwrap();
    let row = |kind| match kind {
        ChatRowKind::Answer {
            index,
            first,
            start,
            end,
        } => Some((index, first, choices()[index].label[start..end].to_owned())),
        _ => None,
    };
    let layout = ChatLayout::new(log.blocks(), width);
    layout.rows.iter().filter_map(|r| row(r.kind)).collect()
}

#[test]
fn an_answer_takes_the_rows_it_needs() {
    let row = |index, first, text: &str| (index, first, text.to_owned());
    // Two for the bar, one for the key, two after it, 15 for the answer.
    let whole = [row(0, true, "Deny"), row(1, true, "Allow this once")];
    assert_eq!(rows(20), whole);
    let cut = [
        row(0, true, "Deny"),
        row(1, true, "Allow this"),
        row(1, false, "once"),
    ];
    assert_eq!(rows(19), cut);
}

#[test]
fn answers_fit_until_their_rows_are_too_short_to_read() {
    assert!(answers_fit(&choices(), 13));
    assert!(!answers_fit(&choices(), 12));
    assert!(!answers_fit(&choices(), 0));
    let short = [DialogChoice::new("No", Some('n'))];
    assert!(answers_fit(&short, 7), "it needs one row");
    assert!(!answers_fit(&short, 6));
}
