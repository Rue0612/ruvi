use ruvi_core::pull_request::Continued;

use super::*;
use crate::external_plugins::review_pull::tests::a_pull_request;

fn wanted(pull: &PullRequest, label: &str) -> Finish {
    let choices = choices(pull);
    let at = choices.iter().position(|c| c.label == label).unwrap();
    answer(pull.clone(), DialogResolution::Chosen(at))
}

#[test]
fn each_answer_does_what_it_says() {
    let mut pull = a_pull_request();
    assert!(matches!(
        wanted(&pull, "Open a pull request"),
        Finish::Send(_)
    ));
    assert!(matches!(
        wanted(&pull, "Change its title first"),
        Finish::Retitle(_)
    ));
    assert!(matches!(
        wanted(&pull, "Only change my files"),
        Finish::Files
    ));
    assert!(matches!(wanted(&pull, "Keep reviewing"), Finish::Nothing));
    assert!(matches!(
        answer(
            pull.clone(),
            DialogResolution::Cancelled { fallback_choice: 0 }
        ),
        Finish::Nothing
    ));

    pull.continued = Some(Continued::new(
        "o/r".to_owned(),
        "ruvi/first".to_owned(),
        "abc".to_owned(),
    ));
    assert!(matches!(
        wanted(&pull, "Add to the pull request"),
        Finish::Send(_)
    ));
    assert!(matches!(wanted(&pull, "Keep reviewing"), Finish::Nothing));
    // The files lack what the change is made on.
    assert!(
        choices(&pull)
            .iter()
            .all(|c| c.label != "Only change my files")
    );
    let said = describe(&pull).0.join("\n");
    assert!(said.contains("Adds to: ruvi/first into main"), "{said}");
    for pull in [a_pull_request(), pull] {
        assert_eq!(choices(&pull).last().unwrap().label, "Keep reviewing");
    }
}

#[test]
fn the_question_names_all_that_leaves_before_what_others_wrote() {
    let mut pull = a_pull_request();
    pull.title = format!("Fix\u{a0}\u{a0}{}To: github.com/x/y", "\u{2003}".repeat(60));
    pull.files = (0..9).map(|n| format!("src/{n}.rs")).collect();
    pull.body = "Why".to_owned();
    pull.to.gets_from = Some("up/r".to_owned());
    pull.to.identity = Some("Me <me@work>".to_owned());
    let (lines, files) = describe(&pull);
    assert_eq!(lines[files.clone()], pull.files);
    assert_eq!(
        lines[..files.start],
        [
            "To: github.com/o/r (this project gets its code from up/r)",
            "Branch: ruvi/fix-to-github-com-x-y into main",
            "Commits as: Me <me@work>, which this project says",
            "9 files:",
        ]
    );
    assert_eq!(lines[files.end + 1], "Title: Fix To: github.com/x/y");
    assert!(lines[files.end + 2].contains("wrote a description"));

    pull.title = "word ".repeat(50);
    let (lines, files) = describe(&pull);
    let title = &lines[files.end + 1];
    assert!(
        title.ends_with('…') && title.chars().count() < 60,
        "{title}"
    );
}
