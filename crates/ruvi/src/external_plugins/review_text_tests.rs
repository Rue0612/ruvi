use ruvi_core::review::HunkDecision;
use ruvi_protocols::plugin::ReviewPullRequestPlan;
use serde_json::json;

use super::super::review_actions::FINISH;
use super::super::review_pull::PullRequest;
use super::super::review_pull::tests::{GITHUB, Rig, rig};
use super::*;

fn planned() -> Rig {
    let mut rig = rig(GITHUB);
    let plan: ReviewPullRequestPlan = serde_json::from_value(json!({
        "title": "Count",
        "body": [
            { "text": "Why" },
            { "text": "- a", "target": { "file": "a.txt", "line": 0 } },
        ],
    }))
    .unwrap();
    rig.ui.reviews.plan(rig.review, Some(&plan));
    rig
}

/// Edits the text with `edit`, and answers with the next question's.
fn edit(rig: &mut Rig, edit: impl Fn(&str) -> Option<String>) -> PullRequest {
    let (review, _) = rig.asked(FINISH, "");
    let (text, planned) = rig.ui.text_to_edit(review).unwrap();
    let typed = edit(&text);
    let written = typed.as_deref().map(|typed| (typed, planned));
    match rig.ui.text_edited(review, written, &mut rig.editor) {
        ReviewCommand::ConfirmFinish {
            pull: Some(pull), ..
        } => *pull,
        other => panic!("{other:?}"),
    }
}

/// The question comes back with the text of the user, and the next edit
/// starts from it.
#[test]
fn the_user_edits_the_title_and_the_description() {
    let mut rig = planned();
    let same = edit(&mut rig, |text| {
        assert_eq!(text, "Count\n\nWhy\n\n- a\n");
        None
    });
    assert_eq!((&*same.title, &*same.body), ("Count", "Why\n\n- a"));
    let mine = edit(&mut rig, |_| Some("\n Mine \n\n\nSo\n\n- b\n\n".to_owned()));
    assert_eq!((&*mine.title, &*mine.body), ("Mine", "So\n\n- b"));
    assert!(!mine.text_is_older);
    let again = edit(&mut rig, |text| {
        assert_eq!(text, "Mine\n\nSo\n\n- b\n");
        Some(text.to_owned())
    });
    assert_eq!(again, mine);
    let empty = edit(&mut rig, |_| Some(" \n".to_owned()));
    assert_eq!((&*empty.title, &*empty.body), ("Count", ""));
}

/// What the user wrote can be about a change that is out by now.
#[test]
fn a_text_from_before_the_review_changed_is_told() {
    let mut rig = planned();
    let mine = edit(&mut rig, |text| Some(text.replace("Why", "So")));
    assert!(!mine.text_is_older);
    let session = rig.ui.reviews.store.get_mut(rig.review).unwrap();
    session.files[0].hunks[0].decision = HunkDecision::Rejected;
    session.files[0].hunks[1].decision = HunkDecision::Accepted;
    let (_, now) = rig.asked(FINISH, "");
    assert_eq!(now.body, mine.body);
    assert!(now.text_is_older);
}

/// A title is a text of the user too, whatever the plugin says by then.
#[test]
fn an_older_title_is_told() {
    let mut rig = planned();
    let mine = edit(&mut rig, |text| Some(text.replace("Count", "Mine")));
    assert_eq!((&*mine.title, mine.text_is_older), ("Mine", false));
    let plan = ReviewPullRequestPlan {
        title: Some("Count all".to_owned()),
        ..rig.ui.reviews.plans[&rig.review].clone()
    };
    rig.ui.reviews.plan(rig.review, Some(&plan));
    let (_, now) = rig.asked(FINISH, "");
    assert_eq!((&*now.title, now.text_is_older), ("Mine", true));
}

/// The plugin may say the same of other code.
#[test]
fn a_text_from_before_more_code_was_accepted_is_told() {
    let mut rig = planned();
    edit(&mut rig, |text| Some(text.replace("Why", "So")));
    let session = rig.ui.reviews.store.get_mut(rig.review).unwrap();
    session.files[0].hunks[1].decision = HunkDecision::Accepted;
    let (_, now) = rig.asked(FINISH, "");
    assert!(now.text_is_older);
    let again = edit(&mut rig, |text| Some(text.to_owned()));
    assert!(!again.text_is_older);
}

/// Saving it as it was leaves the text to the plugin.
#[test]
fn a_text_saved_without_a_change_is_still_the_plugins() {
    let mut rig = planned();
    edit(&mut rig, |text| Some(text.to_owned()));
    let text = &rig.ui.reviews.texts[&rig.review];
    assert_eq!(*text, PullText::default());
}
