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

    pull.continued = Some(Continued {
        branch: "ruvi/first".to_owned(),
        commit: "abc".to_owned(),
    });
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
    let said = describe(&pull).join("\n");
    assert!(said.contains("Adds to: ruvi/first into main"), "{said}");
    for pull in [a_pull_request(), pull] {
        assert_eq!(choices(&pull).last().unwrap().label, "Keep reviewing");
    }
}
