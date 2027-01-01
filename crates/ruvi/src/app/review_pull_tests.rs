use ruvi_core::pull_request::Continued;

use super::*;
use crate::external_plugins::review_pull::tests::a_pull_request;

fn wanted(pull: &PullRequest, label: &str) -> Finish {
    let choices = choices(pull);
    let at = choices.iter().position(|c| c.label == label).unwrap();
    answer(pull.clone(), DialogResolution::Chosen(at))
}

fn described(pull: &PullRequest) -> Body {
    let mut body = Body::default();
    describe(pull, &mut body);
    body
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
    let said = described(&pull).paragraphs.join("\n");
    assert!(said.contains("Adds to: ruvi/first into main"), "{said}");
    let newest = "Brings the newest code of main into that branch.";
    assert!(!said.contains(newest));
    pull.brings_newest = true;
    assert!(described(&pull).paragraphs.iter().any(|row| row == newest));
    for pull in [a_pull_request(), pull] {
        assert_eq!(choices(&pull).last().unwrap().label, "Keep reviewing");
    }
}

#[test]
fn the_question_names_all_that_leaves_before_what_others_wrote() {
    let mut pull = a_pull_request();
    pull.title = format!("Fix {}To: github.com/x/y", "word ".repeat(40));
    pull.files = (0..9).map(|n| format!("src/{n}.rs")).collect();
    pull.body = "Why".to_owned();
    pull.to.gets_from = Some("up/r".to_owned());
    pull.to.identity = Some(Identity {
        name: "Me <me@home>, and more".to_owned(),
        email: "me@work".to_owned(),
    });
    let Body { paragraphs, lists } = described(&pull);
    let listed: Vec<_> = lists.iter().map(|at| &paragraphs[at.clone()]).collect();
    // Whole, and never on a row that begins like one of Ruvi's.
    assert_eq!(listed[0], ["me@work", "Me <me@home>, and more"]);
    assert_eq!(listed[1], pull.files);
    assert_eq!(listed[2], [pull.title]);
    let own = |at: &usize| !lists.iter().any(|list| list.contains(at));
    let own: Vec<_> = (0..paragraphs.len()).filter(own).collect();
    let own: Vec<_> = own.into_iter().map(|at| &*paragraphs[at]).collect();
    assert_eq!(
        own[0],
        "To: github.com/o/r (this project gets its code from up/r)"
    );
    assert!(own[1].starts_with("Branch: ruvi/fix-word-"), "{}", own[1]);
    assert_eq!(
        own[2..],
        [
            "Commits as, which this project says:",
            "9 files:",
            "Title:",
            "The plugin also wrote a description: GitHub's page shows it.",
            "A pull request leaves your files and your branch as they are.",
        ]
    );
}

/// Who didn't read the review sees only here that a file goes.
#[test]
fn the_question_says_which_files_are_deleted() {
    let mut pull = a_pull_request();
    pull.files = ["a.rs", "b.rs", "c.rs"].map(str::to_owned).to_vec();
    pull.deleted = vec!["b.rs".to_owned()];
    let rows = |pull: &PullRequest| {
        let rows = described(pull).paragraphs;
        let from = rows
            .iter()
            .position(|row| row.ends_with("file:") || row.ends_with("files:"));
        let to = rows.iter().position(|row| row == "Title:");
        rows[from.unwrap()..to.unwrap()].to_vec()
    };
    let both = ["2 files:", "a.rs", "c.rs", "Deletes 1 file:", "b.rs"];
    assert_eq!(rows(&pull), both);
    pull.files = pull.deleted.clone();
    assert_eq!(rows(&pull), ["Deletes 1 file:", "b.rs"]);
}
