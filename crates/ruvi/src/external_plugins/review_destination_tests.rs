use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;

use ruvi_core::disk_base::DiskBase;
use ruvi_core::editor::EditorState;
use ruvi_core::pull_request::{Continued, Tickets};
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{PULL_REQUEST_REFUSED, ReviewProposeParams, ReviewUpdateParams};
use serde_json::{Value, json};

use super::*;
use crate::external_plugins::host_ui::PluginUi;
use crate::external_plugins::review_actions::{FINISH, ReviewCommand, SET_TITLE};
use crate::external_plugins::review_pull::EarlierLookup;

const BEFORE: &str = "one\ntwo\nthree\nfour\nfive\n";
const AFTER: &str = "ONE\ntwo\nthree\nfour\nFIVE\n";
const GITHUB: &str = "git@github.com:o/r.git";

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=T", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}");
}

struct Harness {
    dir: tempfile::TempDir,
    _key: tempfile::TempDir,
    ui: PluginUi,
    editor: EditorState,
    review: u64,
}

impl Harness {
    fn new(remote: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("a.txt");
        fs::write(&path, BEFORE).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        git(&root, &["add", "."]);
        git(&root, &["commit", "-qm", "start"]);
        git(&root, &["remote", "add", "origin", remote]);
        git(&root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let on_disk = ruvi_core::io::load_file(&path).unwrap();
        let mut file = ReviewFile::from_texts(path, None, None, BEFORE, AFTER);
        file.disk = Some(DiskBase::of(&on_disk));
        file.hunks[0].decision = HunkDecision::Accepted;
        let mut editor = EditorState::new();
        editor.open_text("mine\n", None);
        let mut ui = PluginUi::default();
        ui.reviews.pull_requests = true;
        let key = tempfile::tempdir().unwrap();
        ui.reviews.tickets = Tickets::new(key.path().join("state/key"));
        let review = ui.reviews.store.insert(ReviewSession {
            plugin: "agent".to_owned(),
            title: "Review".to_owned(),
            root,
            files: vec![file],
            ..ReviewSession::default()
        });
        ui.reviews.open_view(&mut editor, review);
        ui.reviews.show(&mut editor, review, 0, Some(0));
        Self {
            dir,
            _key: key,
            ui,
            editor,
            review,
        }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    fn roots(&self) -> Vec<Root> {
        vec![Root::at_real(self.root())]
    }

    fn defer_propose(
        &mut self,
        plugin: &str,
        params: Value,
    ) -> mpsc::Receiver<Result<Value, ResponseError>> {
        let params: ReviewProposeParams = serde_json::from_value(params).unwrap();
        let roots = self.roots();
        let (tx, rx) = mpsc::channel();
        match self
            .ui
            .reviews
            .earlier_lookup(plugin, &roots, params.pull_request.as_ref())
        {
            EarlierLookup::Pending(root) => {
                self.ui.deferred_reviews.push(DeferredReviewCall {
                    plugin: plugin.to_owned(),
                    reply: ReviewReply::Test(tx),
                    kind: DeferredReviewKind::Propose(params),
                    roots,
                    root,
                });
            }
            EarlierLookup::Ready(_) => {
                let res = self
                    .ui
                    .propose_review(plugin, &params, &mut self.editor, &roots)
                    .map(|r| serde_json::to_value(r).unwrap());
                let _ = tx.send(res);
            }
        }
        rx
    }

    fn defer_update(
        &mut self,
        plugin: &str,
        params: Value,
    ) -> mpsc::Receiver<Result<Value, ResponseError>> {
        let params: ReviewUpdateParams = serde_json::from_value(params).unwrap();
        let roots = self.roots();
        let (tx, rx) = mpsc::channel();
        if let Some(root) = self.ui.pending_update_root(plugin, &params, &roots) {
            self.ui.deferred_reviews.push(DeferredReviewCall {
                plugin: plugin.to_owned(),
                reply: ReviewReply::Test(tx),
                kind: DeferredReviewKind::Update(params),
                roots,
                root,
            });
        } else {
            let res = self
                .ui
                .update_review(plugin, &params, &mut self.editor, &roots)
                .map(|()| Value::Null);
            let _ = tx.send(res);
        }
        rx
    }

    fn pump(&mut self) -> usize {
        let probes = self.ui.take_destination_probes();
        let count = probes.len();
        for probe in probes {
            let found = probe.run();
            self.ui.destination_found(found, &mut self.editor);
        }
        count
    }

    fn issue_continues(&mut self) -> Value {
        let mut all = Continued::new("o/r".to_owned(), "ruvi/review".to_owned(), "abc".to_owned());
        let accepted = BEFORE.replace("one", "ONE");
        all.accept("a.txt".to_owned(), Some(&accepted));
        let ticket = self.ui.reviews.tickets.issue("agent", &all).unwrap();
        json!({
            "branch": all.branch,
            "commit": all.commit,
            "ticket": ticket,
        })
    }
}

fn continues_propose(continues: &Value) -> Value {
    let base = BEFORE.replace("one", "ONE");
    json!({
        "title": "Second",
        "pullRequest": { "continues": continues, "title": "More" },
        "changes": [{
            "path": "a.txt",
            "base": { "text": base },
            "edits": [{
                "start": { "line": 0, "col": 3 },
                "end": { "line": 0, "col": 3 },
                "text": "!"
            }]
        }]
    })
}

/// All five main-thread callers (`review.finish`, `:reviewtitle`, map
/// last-hunk auto-finish, `review/propose`, and `review/update`) defer to a
/// background probe on a cold cache miss instead of running Git synchronously.
#[test]
fn all_five_callers_never_block_on_cold_cache() {
    // 1. `review.finish`
    let mut h = Harness::new(GITHUB);
    assert_eq!(
        h.ui.review_command(FINISH, "", &mut h.editor),
        ReviewCommand::Done(Some(CHECKING_DESTINATION.to_owned()))
    );
    assert_eq!(h.pump(), 1);
    assert!(matches!(
        h.ui.resume_finish(&mut h.editor),
        Some(ReviewCommand::ConfirmFinish {
            pull: Some(_),
            by_itself: true,
            ..
        })
    ));

    // 2. `:reviewtitle`
    let mut h = Harness::new(GITHUB);
    assert_eq!(
        h.ui.review_command(SET_TITLE, "Better title", &mut h.editor),
        ReviewCommand::Done(Some(CHECKING_DESTINATION.to_owned()))
    );
    assert_eq!(h.pump(), 1);
    match h.ui.resume_finish(&mut h.editor) {
        Some(ReviewCommand::ConfirmFinish {
            pull: Some(pull), ..
        }) => assert_eq!(pull.title, "Better title"),
        other => panic!("expected ConfirmFinish after :reviewtitle, got {other:?}"),
    }

    // 3. Map last-hunk auto-finish (`ask_or_finish(..., true)`)
    let mut h = Harness::new(GITHUB);
    let session = h.ui.reviews.store.get_mut(h.review).unwrap();
    session.files[0].hunks[1].decision = HunkDecision::Accepted;
    let cmd = h.ui.ask_or_finish(h.review, &mut h.editor, true);
    assert_eq!(
        cmd,
        ReviewCommand::Done(Some(CHECKING_DESTINATION.to_owned()))
    );
    assert_eq!(h.pump(), 1);
    assert!(matches!(
        h.ui.resume_finish(&mut h.editor),
        Some(ReviewCommand::ConfirmFinish {
            pull: Some(_),
            by_itself: true,
            ..
        })
    ));

    // 4. `review/propose` with `continues`
    let mut h = Harness::new(GITHUB);
    let continues = h.issue_continues();
    let rx = h.defer_propose("agent", continues_propose(&continues));
    assert!(
        rx.try_recv().is_err(),
        "propose RPC must defer on cold cache"
    );
    assert_eq!(h.pump(), 1);
    let reply = rx.try_recv().expect("propose RPC must reply after probe");
    let proposed_id = reply.unwrap()["review"].as_u64().unwrap();

    // 5. `review/update` with `continues` after cache expires
    h.ui.reviews.destinations.expire_for_test(&h.root());
    let rx = h.defer_update(
        "agent",
        json!({
            "review": proposed_id,
            "pullRequest": { "continues": continues, "title": "Updated" }
        }),
    );
    assert!(
        rx.try_recv().is_err(),
        "update RPC must defer on cold cache"
    );
    assert_eq!(h.pump(), 1);
    assert!(rx.try_recv().unwrap().is_ok());
}

/// Editing a review while a background destination lookup is in flight
/// invalidates the pending finish so no stale `ConfirmFinish` dialog opens.
#[test]
fn editing_review_while_probe_in_flight_prevents_stale_confirm_finish() {
    let mut h = Harness::new(GITHUB);
    assert_eq!(
        h.ui.review_command(FINISH, "", &mut h.editor),
        ReviewCommand::Done(Some(CHECKING_DESTINATION.to_owned()))
    );
    // Simulate an edit/update bumping the review's revision while probe runs.
    h.ui.reviews.store.get_mut(h.review).unwrap().revision += 1;
    assert_eq!(h.pump(), 1);
    assert_eq!(h.ui.resume_finish(&mut h.editor), None);
}

/// Modifying `.git/config` (`user.email` or `remote.origin.url`) invalidates
/// the cached `Destination` on the next lookup.
#[test]
fn modifying_git_config_invalidates_cached_destination() {
    let mut h = Harness::new(GITHUB);
    let root = h.root();
    assert_eq!(h.ui.reviews.destinations.get(&root), CacheLookup::Miss);
    let _ = h.ui.reviews.destinations.request_probe(&root);
    assert_eq!(h.pump(), 1);
    let CacheLookup::Hit(first) = h.ui.reviews.destinations.get(&root) else {
        panic!("expected cache hit");
    };
    assert_eq!(first.repository, "o/r");
    assert_eq!(first.identity, None);

    // Changing `user.email` in `.git/config` invalidates the cache.
    git(&root, &["config", "user.email", "new@example.com"]);
    assert_eq!(h.ui.reviews.destinations.get(&root), CacheLookup::Miss);
    let _ = h.ui.reviews.destinations.request_probe(&root);
    assert_eq!(h.pump(), 1);
    let CacheLookup::Hit(second) = h.ui.reviews.destinations.get(&root) else {
        panic!("expected cache hit");
    };
    assert_eq!(second.identity.unwrap().email, "new@example.com");

    // Changing `remote.origin.url` in `.git/config` also invalidates the cache.
    git(
        &root,
        &["remote", "set-url", "origin", "git@github.com:o/other.git"],
    );
    assert_eq!(h.ui.reviews.destinations.get(&root), CacheLookup::Miss);
    let _ = h.ui.reviews.destinations.request_probe(&root);
    assert_eq!(h.pump(), 1);
    let CacheLookup::Hit(third) = h.ui.reviews.destinations.get(&root) else {
        panic!("expected cache hit");
    };
    assert_eq!(third.repository, "o/other");
}

/// Concurrent requests for the same canonical root spawn only one probe, and
/// stopping a plugin cancels its deferred RPCs with `REQUEST_CANCELLED`.
#[test]
fn deduplicates_in_flight_probes_and_cancels_on_plugin_disconnect() {
    let mut h = Harness::new(GITHUB);
    let continues = h.issue_continues();
    let rx1 = h.defer_propose("agent", continues_propose(&continues));
    let rx2 = h.defer_propose("agent", continues_propose(&continues));
    assert_eq!(h.ui.reviews.destinations.in_flight_count(), 1);
    assert_eq!(h.ui.take_destination_probes().len(), 1);

    // Plugin disconnects before the probe completes.
    let _ = h.ui.retain_running(&mut h.editor, &BTreeSet::new());
    for rx in [rx1, rx2] {
        let err = rx.try_recv().unwrap().unwrap_err();
        assert_eq!(err.code, error_codes::REQUEST_CANCELLED);
    }

    // Non-GitHub remote refuses deferred `continues` RPC after probe.
    let mut other = Harness::new("git@example.com:o/r.git");
    let continues = other.issue_continues();
    let rx = other.defer_propose("agent", continues_propose(&continues));
    assert_eq!(other.pump(), 1);
    assert_eq!(
        rx.try_recv().unwrap().unwrap_err().code,
        PULL_REQUEST_REFUSED
    );
}
