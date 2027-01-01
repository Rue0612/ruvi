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
    describe(pull, Some("1 accepted, 0 rejected".to_owned()), &mut body);
    body
}

/// What is in the parts of `body` that look like `look`.
fn parts(body: &Body, look: DialogLook) -> Vec<&[String]> {
    let parts = body.parts.iter().filter(|(_, it)| *it == look);
    parts.map(|(at, _)| &body.paragraphs[at.clone()]).collect()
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

/// A plugin shows nothing before it is on GitHub, so the question does.
#[test]
fn what_a_plugin_opens_is_all_in_the_question() {
    let mut pull = a_pull_request();
    pull.body = "\nWhy\n\n \n\u{2800}\n- one\n  more\nTo: github.com/x/y\n\n".to_owned();
    pull.opened_by = OpenedBy::Plugin("github".to_owned());
    let body = described(&pull);
    assert!(body.paragraphs.iter().any(|row| row == "Opened by: github"));
    let page = [
        &*pull.title,
        "",
        "Why",
        "",
        "- one",
        "  more",
        "To: github.com/x/y",
    ];
    assert_eq!(parts(&body, DialogLook::Page), [page]);

    pull.opened_by = OpenedBy::AnyOf(vec!["a".to_owned(), "b".to_owned()]);
    let said = described(&pull).paragraphs.join("\n");
    assert!(
        said.contains("More than one plugin could:\na\nb\n"),
        "{said}"
    );
    assert!(said.contains("GitHub's page shows it"), "{said}");
}

/// A closed or merged one gets nothing more, and the question says so.
#[test]
fn a_new_pull_request_after_an_earlier_one_says_why() {
    let mut pull = a_pull_request();
    let mut earlier = Continued::new("o/r".to_owned(), "ruvi/first".to_owned(), "abc".to_owned());
    for (standing, why) in [(Standing::Merged, MERGED), (Standing::Closed, CLOSED)] {
        earlier.standing = standing;
        pull.continued = Some(earlier.clone());
        let rows = described(&pull).paragraphs;
        assert!(rows.iter().any(|row| row == why), "{rows:?}");
        assert!(rows[2].starts_with("Branch: ruvi/"), "{rows:?}");
        let labels: Vec<_> = choices(&pull).into_iter().map(|c| c.label).collect();
        let only_there = [
            "Open a pull request",
            "Change its title first",
            "Keep reviewing",
        ];
        assert_eq!(labels, only_there);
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
    let body = described(&pull);
    // Whole, and never on a row that begins like one of Ruvi's.
    let facts = parts(&body, DialogLook::Facts).concat();
    assert_eq!(
        facts[..2],
        ["Review: 1 accepted, 0 rejected", "To: github.com/o/r"]
    );
    assert!(facts[2].starts_with("Branch: ruvi/fix-word-"), "{facts:?}");
    assert_eq!(facts[3], "9 files: src/0.rs");
    assert_eq!(facts[4..].len(), 8);
    assert!(facts[4..].iter().all(|row| row.starts_with(": src/")));
    let lists = parts(&body, DialogLook::List);
    assert_eq!(
        lists,
        [vec!["up/r"], vec!["me@work", "Me <me@home>, and more"]]
    );
    assert_eq!(parts(&body, DialogLook::Page), [[pull.title]]);
    let own = |at: &usize| !body.parts.iter().any(|(part, _)| part.contains(at));
    let own = (0..body.paragraphs.len()).filter(own);
    let own: Vec<_> = own.map(|at| &*body.paragraphs[at]).collect();
    assert_eq!(
        own,
        [
            "This project gets its code from:",
            "Commits as, which this project says:",
            "What GitHub will show:",
            "The plugin also wrote a description: GitHub's page shows it.",
            "A pull request leaves your files and your branch as they are.",
        ]
    );
}

/// The title is also what the commit says, which goes to the open one.
#[test]
fn adding_to_a_pull_request_says_what_its_commit_is_called() {
    let mut pull = a_pull_request();
    let commit = format!("Commit: {}", pull.title);
    assert!(!described(&pull).paragraphs.contains(&commit));
    let earlier = Continued::new("o/r".to_owned(), "ruvi/first".to_owned(), "abc".to_owned());
    pull.continued = Some(earlier);
    assert!(described(&pull).paragraphs.contains(&commit));
}

/// Who didn't read the review sees only here that a file goes.
#[test]
fn the_question_says_which_files_are_deleted() {
    let mut pull = a_pull_request();
    pull.files = ["a.rs", "b.rs", "c.rs"].map(str::to_owned).to_vec();
    pull.deleted = vec!["b.rs".to_owned()];
    let rows = |pull: &PullRequest| {
        let body = described(pull);
        parts(&body, DialogLook::Facts).concat()[3..].to_vec()
    };
    assert_eq!(rows(&pull), ["2 files: a.rs", ": c.rs", "1 deleted: b.rs"]);
    pull.files = pull.deleted.clone();
    assert_eq!(rows(&pull), ["1 deleted: b.rs"]);
}
