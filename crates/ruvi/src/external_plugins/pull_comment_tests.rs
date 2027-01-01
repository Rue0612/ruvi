//! Sending the notes on a pull request: what goes out, once, and what is said.

use super::super::pull_read::tests::an_end;
use super::*;

const REPOSITORY: &str = "o/r";

fn reviews(plugins: &[&str]) -> PluginReviews {
    let mut reviews = PluginReviews::default();
    reviews.openers.plugins = plugins.iter().map(|&name| name.to_owned()).collect();
    reviews
}

/// The end of a reading, as `reviews` would show it now.
fn end_in(reviews: &PluginReviews) -> ReadingEnd {
    let mut end = an_end();
    end.comment_way = reviews.comment_way(REPOSITORY, end.number, &end.comment());
    end
}

fn came(reviews: &mut PluginReviews, result: Result<u64, &str>) -> String {
    let (_, params) = reviews.readings.comments.wanted.pop().unwrap();
    let result = result.map_err(str::to_owned);
    reviews.commented(Commented { params, result })
}

#[test]
fn the_notes_go_out_once_as_they_were_shown() {
    let mut reviews = reviews(&["gh"]);
    let end = end_in(&reviews);
    assert_eq!(end.comment_way, CommentWay::Plugin("gh".to_owned()));
    assert!(reviews.send_notes(&end).is_some());
    let wanted = &reviews.readings.comments.wanted;
    let params = PullRequestCommentParams {
        repository: REPOSITORY.to_owned(),
        number: 426,
        body: end.comment(),
    };
    assert_eq!(wanted[..], [("gh".to_owned(), params)]);
    // Also while it is on its way.
    assert_eq!(end_in(&reviews).comment_way, CommentWay::Sent);
    let said = came(&mut reviews, Ok(99));
    let page = "https://github.com/o/r/pull/426#issuecomment-99";
    assert!(said.ends_with(page), "{said}");
    assert_eq!(end_in(&reviews).comment_way, CommentWay::Sent);

    let mut more = an_end();
    more.notes
        .push(("b.rs:2".to_owned(), "and this".to_owned()));
    let way = reviews.comment_way(REPOSITORY, 426, &more.comment());
    assert_eq!(way, CommentWay::Plugin("gh".to_owned()));
}

#[test]
fn notes_that_did_not_arrive_can_go_again() {
    for result in [Err("not signed in\u{1b}"), Ok(0)] {
        let mut reviews = reviews(&["gh"]);
        let end = end_in(&reviews);
        let _ = reviews.send_notes(&end);
        let said = came(&mut reviews, result);
        assert!(said.contains("may not be on #426"), "{said}");
        assert!(!said.contains('\u{1b}'), "{said}");
        assert_eq!(end_in(&reviews).comment_way, end.comment_way);
    }
}

/// An answer about older notes doesn't make newer ones look unsent.
#[test]
fn a_late_refusal_is_only_about_its_own_notes() {
    let mut reviews = reviews(&["gh"]);
    let older = end_in(&reviews);
    let _ = reviews.send_notes(&older);
    let mut newer = older;
    newer.notes[0].1 = "other".to_owned();
    let _ = reviews.send_notes(&newer);
    let newest = reviews.readings.comments.wanted.pop();
    let _ = came(&mut reviews, Err("no"));
    assert!(newest.is_some());
    let way = reviews.comment_way(REPOSITORY, 426, &newer.comment());
    assert_eq!(way, CommentWay::Sent);
}

#[test]
fn nobody_sends_without_one_plugin_for_it_or_room() {
    for plugins in [&[][..], &["a", "b"]] {
        let mut reviews = reviews(plugins);
        let end = end_in(&reviews);
        assert_eq!(end.comment_way, CommentWay::Nobody);
        assert_eq!(reviews.send_notes(&end), None);
        assert_eq!(reviews.readings.comments.wanted.len(), 0);
    }
    let long = "x".repeat(MAX_COMMENT_CHARS + 1);
    let way = reviews(&["gh"]).comment_way(REPOSITORY, 426, &long);
    assert_eq!(way, CommentWay::TooLong);
}

/// The author of the code chose the path, so it can't leave its place.
#[test]
fn a_path_stays_code_in_the_comment() {
    let mut end = an_end();
    end.notes[0].0 = "a`@everyone``b.rs:1".to_owned();
    let comment = end.comment();
    assert!(
        comment.contains("- ``` a`@everyone``b.rs:1 ```: say why\n"),
        "{comment}"
    );
    assert!(comment.contains("0123456"), "{comment}");
    assert!(comment.ends_with("Not read yet: 1 file.\n"), "{comment}");
}
