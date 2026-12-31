//! Reviews that change between the question and the end of the sending.

use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use super::*;

#[test]
fn a_question_about_an_older_review_sends_nothing() {
    let mut rig = rig(GITHUB);
    let (review, pull) = rig.asked(FINISH, "");
    rig.ui.reviews.store.get_mut(rig.review).unwrap().revision += 1;
    let refused = rig.ui.start_sending(review, pull);
    assert_eq!(refused, Err(REVIEW_CHANGED.to_owned()));
}

/// The answer is about the text the user read, for a pull request and for
/// their files.
#[test]
fn a_question_about_an_older_text_does_nothing() {
    let mut rig = rig(GITHUB);
    let (review, pull) = rig.asked(FINISH, "");
    let draft = rig.ui.reviews.draft_of(rig.review, 0).unwrap();
    let rope = rig.editor.buffer(draft).unwrap().rope();
    let edit = Edit::new(ByteIdx(0), ByteIdx(3), "other");
    let changes = ChangeSet::single(edit, rope).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    rig.editor.commit_buffer(draft, tx).unwrap();
    let said = rig.ui.confirm_finish(review, &mut rig.editor);
    assert_eq!(said.as_deref(), Some(REVIEW_CHANGED));
    assert_eq!(rig.on_disk(), BEFORE);
    let refused = rig.ui.start_sending(review, pull);
    assert_eq!(refused, Err(REVIEW_CHANGED.to_owned()));
    // Asked again, it is about the new one.
    assert!(
        rig.sending().changes[0]
            .after
            .as_ref()
            .unwrap()
            .starts_with("other")
    );
}

/// Its plugin hears what came of it, also when the user closed the tab.
#[test]
fn a_review_without_its_tab_ends_with_its_sending() {
    let sent = Sent {
        branch: "ruvi/review".to_owned(),
        commit: "abc".to_owned(),
        joined: Vec::new(),
    };
    for result in [Ok(sent), Err("no network".to_owned())] {
        let arrived = result.is_ok();
        let mut rig = rig(GITHUB);
        let sending = rig.sending();
        rig.editor.close_active_window().unwrap();
        let _ = rig.ui.sync_reviews(&mut rig.editor);
        assert_eq!(rig.ui.resolved, []);
        rig.end(sending, result);
        let _ = rig.ui.sync_reviews(&mut rig.editor);
        assert!(!rig.is_open());
        assert_eq!(rig.ui.resolved.len(), 1);
        let params = &rig.ui.resolved[0].params;
        assert_eq!(params.pull_request.is_some(), arrived);
    }
}

#[test]
fn a_review_that_did_not_arrive_stays_as_it_was() {
    let mut rig = rig(GITHUB);
    let sending = rig.sending();
    rig.end(sending, Err("no network".to_owned()));
    assert!(rig.is_open());
    assert_eq!(rig.ui.resolved, []);
    // It can be tried again.
    let _ = rig.sending();
}
