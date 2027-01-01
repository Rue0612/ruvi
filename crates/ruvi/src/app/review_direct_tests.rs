use super::*;
use crate::external_plugins::review_pull::tests::a_pull_request;

#[test]
fn the_question_says_it_was_not_read_and_starts_on_reading() {
    let question = question(&a_pull_request());
    assert!(question.body[0].starts_with(UNREAD));
    assert!(question.body[1].starts_with("To: github.com/o/r"));
    assert!(question.body.iter().any(|row| row == "1 file: a.txt"));
    assert_eq!((question.selected, question.cancel), (READ, READ));
    let labels: Vec<_> = question.choices.iter().map(|c| &*c.label).collect();
    assert_eq!(labels, ["Open a pull request", "Read it first"]);
}
