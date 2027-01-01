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

/// The user's file has the newest base by then, and the review starts there.
#[test]
fn a_file_of_the_pull_request_from_the_users_files_brings_the_base() {
    let mut rig = rig(GITHUB);
    let continues = rig.first();
    let mut only_new = second(&continues);
    only_new["changes"].as_array_mut().unwrap().remove(0);
    rig.propose("agent", only_new).unwrap();
    rig.accept_all();
    assert!(!rig.asked(FINISH, "").1.brings_newest);

    let mut solved = second(&continues);
    solved["changes"][0].as_object_mut().unwrap().remove("base");
    rig.propose("agent", solved).unwrap();
    rig.accept_all();
    let sending = rig.sending();
    assert!(sending.pull.brings_newest && sending.pull.continued.is_some());
    let from: Vec<_> = sending.changes.iter().map(|c| c.on_pull).collect();
    assert_eq!(from, [false, true, true]);
    assert_eq!(sending.changes[0].before, BEFORE);
}

impl Rig {
    pub(crate) fn pump_destinations(&mut self) {
        for probe in self.ui.take_destination_probes() {
            let found = probe.run();
            self.ui.destination_found(found, &mut self.editor);
        }
    }

    pub(super) fn run_command(&mut self, id: &str, args: &str) -> ReviewCommand {
        let cmd = self.ui.review_command(id, args, &mut self.editor);
        if self.ui.reviews.destinations.in_flight_count() > 0 {
            self.pump_destinations();
            if let Some(resumed) = self.ui.resume_finish(&mut self.editor) {
                return resumed;
            }
        }
        cmd
    }

    pub(super) fn warm_earlier(
        &mut self,
        plugin: &str,
        roots: &[Root],
        plan: Option<&ReviewPullRequestPlan>,
    ) {
        if let EarlierLookup::Pending(_) = self.ui.reviews.earlier_lookup(plugin, roots, plan) {
            self.pump_destinations();
        }
    }

    pub(super) fn propose(&mut self, plugin: &str, params: Value) -> Result<u64, ResponseError> {
        let params: ReviewProposeParams = serde_json::from_value(params).unwrap();
        let roots = self.roots();
        self.warm_earlier(plugin, &roots, params.pull_request.as_ref());
        let result = self
            .ui
            .propose_review(plugin, &params, &mut self.editor, &roots)?;
        self.pump_destinations();
        self.review = result.review.0;
        Ok(self.review)
    }

    pub(super) fn update(&mut self, params: Value) -> Result<(), ResponseError> {
        let params: ReviewUpdateParams = serde_json::from_value(params).unwrap();
        let roots = self.roots();
        let kept = self.ui.reviews.plans.get(&params.review.0).cloned();
        self.warm_earlier(
            "agent",
            &roots,
            params.pull_request.as_ref().or(kept.as_ref()),
        );
        let res = self
            .ui
            .update_review("agent", &params, &mut self.editor, &roots);
        self.pump_destinations();
        res
    }
}
