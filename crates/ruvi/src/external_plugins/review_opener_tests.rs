//! Reviews whose pull request a plugin opens (decision 0161).

use ruvi_core::pull_request::Standing;
use ruvi_protocols::plugin::PullRequestState;

use super::super::super::review_direct::Direct;
use super::super::super::review_opener::OpenedBy;
use super::*;

const OPENER: &str = "github";

/// A rig where `plugins` open pull requests.
fn with(plugins: &[&str]) -> Rig {
    let mut rig = rig(GITHUB);
    let plugins = plugins.iter().map(|&name| name.to_owned());
    rig.ui.reviews.openers.plugins = plugins.collect();
    // No browser starts: the message says so, with the address.
    rig.ui.browser = vec!["/no/browser".to_owned(), "{url}".to_owned()];
    rig
}

/// A review that goes on the pull request of the first one.
fn later(rig: &mut Rig) -> u64 {
    let continues = rig.first();
    rig.ui.reviews.openers.take_wanted();
    let id = rig.propose("agent", second(&continues)).unwrap();
    rig.accept_all();
    id
}

fn sent() -> Sent {
    Sent {
        branch: "ruvi/review".to_owned(),
        commit: "abc".to_owned(),
        joined: vec!["b.txt".to_owned()],
    }
}

impl Rig {
    fn wanted(&mut self) -> Vec<String> {
        self.ui.reviews.openers.take_wanted()
    }

    fn said(&mut self, state: Option<PullRequestState>) {
        let review = self.review;
        self.ui.reviews.openers.said(review, "ruvi/review", state);
    }

    fn resumed(&mut self) -> Option<PullRequest> {
        match self.ui.resume_finish(&mut self.editor)? {
            ReviewCommand::ConfirmFinish {
                by_itself: true,
                pull: Some(pull),
                ..
            } => Some(*pull),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn one_plugin_opens_it_and_of_two_none() {
    let mut nobody = with(&[]);
    assert_eq!(nobody.asked(FINISH, "").1.opened_by, OpenedBy::User);
    let mut one = with(&[OPENER]);
    let by = OpenedBy::Plugin(OPENER.to_owned());
    assert_eq!(one.asked(FINISH, "").1.opened_by, by);
    let mut two = with(&["a", "b"]);
    let by = OpenedBy::AnyOf(vec!["a".to_owned(), "b".to_owned()]);
    assert_eq!(two.asked(FINISH, "").1.opened_by, by);
    let sending = two.sending();
    two.end(sending, Ok(sent()));
    assert_eq!(two.wanted(), [""; 0]);
}

#[test]
fn the_plugin_is_asked_after_the_push_and_the_review_hears_the_number() {
    let mut rig = with(&[OPENER]);
    let review = rig.review;
    let sending = rig.sending();
    // Nothing before the code is there.
    assert_eq!(rig.wanted(), [""; 0]);
    rig.end(sending, Ok(sent()));
    assert_eq!(rig.wanted(), ["github open ruvi/review Review"]);

    let said = rig.ui.pull_opened(review, Ok(7)).unwrap();
    assert_eq!(
        said,
        "Sent to ruvi/review. It also has changes that no review showed you: \
         b.txt. Read them on GitHub. \
         Pull request #7: https://github.com/o/r/pull/7"
    );
    let notices = rig.ui.take_notices();
    let names: Vec<_> = notices.iter().map(|n| (&*n.plugin, n.method)).collect();
    let (resolved, opened) = ("review/resolved", "review/pull-request");
    assert_eq!(names, [("agent", resolved), ("agent", opened)]);
    let url = "https://github.com/o/r/pull/7";
    let told = json!({ "review": review, "repository": "o/r", "branch": "ruvi/review",
        "number": 7, "url": url });
    assert_eq!(notices[1].params, told);
    // A second answer is about nothing.
    assert_eq!(rig.ui.pull_opened(review, Ok(8)), None);
}

/// The code is on GitHub already: its page does the rest.
#[test]
fn a_plugin_that_fails_leaves_the_page() {
    for result in [Err("sign in first: \u{202e}x".to_owned()), Ok(0)] {
        let mut rig = with(&[OPENER]);
        let (review, sending) = (rig.review, rig.sending());
        rig.end(sending, Ok(sent()));
        rig.ui.take_notices();
        let said = rig.ui.pull_opened(review, result.clone()).unwrap();
        let why = result
            .err()
            .map_or("no number", |_| "sign in first: <U+202E>x");
        assert!(said.contains(why), "{said}");
        let page = "https://github.com/o/r/compare/main...ruvi/review?";
        assert!(said.contains(page), "{said}");
        assert!(rig.ui.take_notices().is_empty());
    }
}

#[test]
fn a_push_that_failed_asks_for_nothing() {
    let mut rig = with(&[OPENER]);
    let sending = rig.sending();
    rig.end(sending, Err("no network".to_owned()));
    assert_eq!(rig.wanted(), [""; 0]);
}

/// Also when the plugin of the review is gone by then.
#[test]
fn it_is_opened_for_a_review_that_is_gone() {
    let mut rig = with(&[OPENER]);
    let sending = rig.sending();
    rig.ui.reviews.store.remove(rig.review);
    rig.end(sending, Ok(sent()));
    assert_eq!(rig.wanted().len(), 1);
}

#[test]
fn the_question_about_a_later_review_waits_for_the_state() {
    for (state, standing) in [
        (Some(PullRequestState::Open), Standing::Open),
        (Some(PullRequestState::None), Standing::Open),
        (None, Standing::Open),
        (Some(PullRequestState::Closed), Standing::Closed),
        (Some(PullRequestState::Merged), Standing::Merged),
    ] {
        let mut rig = with(&[OPENER]);
        let review = later(&mut rig);
        for _ in 0..2 {
            let waits = rig.command(FINISH, "");
            assert!(matches!(waits, ReviewCommand::Done(Some(_))), "{waits:?}");
        }
        // Asked once.
        assert_eq!(rig.wanted(), ["github state ruvi/review"]);
        assert_eq!(rig.resumed(), None);
        // An answer about another one doesn't count.
        let openers = &mut rig.ui.reviews.openers;
        openers.said(review, "ruvi/other", Some(PullRequestState::Merged));
        assert_eq!(rig.resumed(), None);
        rig.said(state);
        let pull = rig.resumed().unwrap();
        assert_eq!(pull.continued.as_ref().unwrap().standing, standing);
        assert_eq!(pull.adds_to().is_some(), standing == Standing::Open);
        assert_eq!(rig.resumed(), None);
        // Another title is no new question to GitHub, but another end is.
        let _ = rig.asked(SET_TITLE, "Mine");
        assert_eq!(rig.wanted(), [""; 0]);
        let _ = rig.command(FINISH, "");
        assert_eq!(rig.wanted().len(), 1);
    }
}

/// The question never follows the user to another place.
#[test]
fn an_answer_for_a_review_that_the_user_left_asks_nothing() {
    let mut rig = with(&[OPENER]);
    let _ = later(&mut rig);
    let _ = rig.command(FINISH, "");
    rig.editor.new_tab();
    rig.said(Some(PullRequestState::Merged));
    assert_eq!(rig.resumed(), None);
}

/// Without a plugin it is as before: what the code says counts.
#[test]
fn without_a_plugin_nobody_is_asked() {
    let mut rig = with(&[]);
    let _ = later(&mut rig);
    assert!(rig.asked(FINISH, "").1.adds_to().is_some());
}

/// A conflict with the newest code doesn't matter after a merge.
#[test]
fn a_merged_one_brings_no_newest_code() {
    let mut rig = with(&[OPENER]);
    let continues = rig.first();
    rig.wanted();
    let mut solved = second(&continues);
    solved["changes"][0].as_object_mut().unwrap().remove("base");
    rig.propose("agent", solved).unwrap();
    rig.accept_all();
    let _ = rig.command(FINISH, "");
    rig.said(Some(PullRequestState::Merged));
    assert!(!rig.resumed().unwrap().brings_newest);
}

#[test]
fn an_unread_review_waits_for_the_state_too() {
    let mut rig = with(&[OPENER]);
    rig.ui.reviews.direct.listed = vec!["agent".to_owned()];
    let continues = rig.first();
    rig.wanted();
    let mut more = second(&continues);
    more["pullRequest"]["direct"] = json!(true);
    rig.propose("agent", more).unwrap();
    for _ in 0..2 {
        assert_eq!(rig.ui.next_direct(&mut rig.editor), None);
    }
    assert_eq!(rig.wanted(), ["github state ruvi/review"]);
    rig.said(Some(PullRequestState::Closed));
    let Some(Direct::Ask(_, pull)) = rig.ui.next_direct(&mut rig.editor) else {
        panic!("it didn't ask");
    };
    assert_eq!(pull.continued.unwrap().standing, Standing::Closed);
    assert!(pull.unread);
}

/// The question shows all that goes out, and no more than GitHub takes.
#[test]
fn a_description_is_cut_before_the_question() {
    let mut rig = with(&[OPENER]);
    let plan = json!({ "body": [{ "text": "a line\n".repeat(20_000) }] });
    rig.update(json!({ "review": rig.review, "pullRequest": plan }))
        .unwrap();
    rig.accept_all();
    let body = rig.asked(FINISH, "").1.body;
    assert!(body.len() <= 65_536 && body.ends_with("didn't fit here._\n"));
}
