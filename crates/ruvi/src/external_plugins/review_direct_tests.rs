//! Reviews whose plugin asks to send them unread (decision 0155).

use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use super::super::super::review_direct::Direct;
use super::*;

/// A new review of `a.txt` whose plugin asks for the direct way.
fn direct_review(rig: &mut Rig) -> u64 {
    rig.propose("agent", direct("a.txt", &json!({}))).unwrap()
}

/// A review that writes `path` whole, with `more` about its pull request.
fn direct(path: &str, more: &Value) -> Value {
    let mut plan = json!({ "direct": true, "title": "Louder" });
    let more = more.as_object().unwrap().clone();
    plan.as_object_mut().unwrap().extend(more);
    json!({
        "pullRequest": plan,
        "changes": [{ "path": path, "edits": [{
            "start": { "line": 0, "col": 0 }, "end": { "line": 0, "col": 0 },
            "text": "new\n" }] }],
    })
}

/// A rig that lets `agent` ask, without the review it starts with.
fn listed() -> Rig {
    let mut rig = rig(GITHUB);
    rig.ui.reviews.direct.listed = vec!["agent".to_owned()];
    rig.ui.reviews.store.remove(rig.review);
    rig
}

impl Rig {
    fn next(&mut self) -> Option<Direct> {
        self.ui.next_direct(&mut self.editor)
    }

    fn ask(&mut self) -> (ReviewAt, PullRequest) {
        match self.next() {
            Some(Direct::Ask(review, pull)) => (review, *pull),
            other => panic!("{other:?}"),
        }
    }

    /// Why the review has to be read, which then waits as any other.
    fn must_read(&mut self) -> String {
        let Some(Direct::Read(why)) = self.next() else {
            panic!("it asked");
        };
        assert_eq!(self.next(), None);
        assert!(self.waits());
        why
    }

    /// Whether the review is open, with no answer in it.
    fn waits(&self) -> bool {
        let mut sessions = self.ui.reviews.store().sessions().iter();
        let session = sessions.find(|s| s.id == self.review).unwrap();
        let mut hunks = session.files.iter().flat_map(|file| &file.hunks);
        hunks.all(|hunk| hunk.decision == HunkDecision::Pending)
    }
}

fn arrived() -> Sent {
    Sent {
        branch: "ruvi/louder".to_owned(),
        commit: "abc".to_owned(),
        joined: Vec::new(),
    }
}

#[test]
fn all_of_it_goes_after_one_yes() {
    let mut rig = listed();
    let _ = direct_review(&mut rig);
    let (review, pull) = rig.ask();
    assert!(pull.unread);
    assert_eq!(
        (&*pull.title, &*pull.files),
        ("Louder", &["a.txt".to_owned()][..])
    );
    // It is asked once, whatever its plugin says later.
    assert_eq!(rig.next(), None);
    let sending = rig.ui.start_sending(review, pull).unwrap();
    let after = format!("new\n{BEFORE}");
    assert_eq!(sending.changes[0].after.as_deref(), Some(&*after));
    rig.end(sending, Ok(arrived()));
    assert!(!rig.is_open());
    assert_eq!(rig.on_disk(), BEFORE);
    let params = &rig.ui.resolved[0].params;
    assert_eq!(params.decision, ReviewDecision::Accepted);
    assert!(params.pull_request.as_ref().unwrap().unread);
}

/// Off until the user names the plugin.
#[test]
fn only_a_plugin_that_the_user_names_may_ask() {
    let config = crate::RuviConfig::default().pull_requests;
    assert_eq!(config.direct_pull_requests, [""; 0]);
    let text = "direct_pull_requests = [\"agent\"]";
    let config: crate::RuviConfig = toml::from_str(text).unwrap();
    let mut rig = listed();
    rig.ui.reviews.set_pull_requests(&config.pull_requests);
    assert_eq!(rig.ui.reviews.direct.listed, ["agent"]);
    assert!(rig.ui.reviews.pull_requests);
    for named in [&[][..], &["other"]] {
        let mut rig = listed();
        rig.ui.reviews.direct.listed = named.iter().map(|&name| name.to_owned()).collect();
        let _ = direct_review(&mut rig);
        let why = rig.must_read();
        assert!(why.contains("doesn't name agent"), "{why}");
    }
}

#[test]
fn what_can_run_by_itself_is_read() {
    for path in [
        ".github/workflows/ci.yml",
        "build.rs",
        "Cargo.toml",
        "AGENTS.md",
        ".cargo/config.toml",
        ".circleci/config.yml",
        ".gitlab-ci.yml",
        "tools/a/action.yml",
        ".gitattributes",
        "docs/.gitattributes",
    ] {
        let mut rig = listed();
        let file = rig.dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "").unwrap();
        let _ = rig.propose("agent", direct(path, &json!({}))).unwrap();
        let why = rig.must_read();
        assert!(why.contains(path), "{why}");
        fs::write(&file, "old\n").unwrap();
        let delete = json!({ "pullRequest": { "direct": true },
            "changes": [{ "path": path, "delete": true }] });
        let _ = rig.propose("agent", delete).unwrap();
        let why = rig.must_read();
        assert!(why.contains(path), "{why}");
    }
}

/// Nobody can say what files hold that only the pull request has.
#[test]
fn a_pull_request_with_such_files_goes_on_only_after_reading() {
    for (earlier, must) in [
        ("notes.txt", None),
        ("x/Cargo.toml", Some("what a build runs")),
        ("x/.gitattributes", Some("what GitHub shows")),
    ] {
        let mut rig = rig(GITHUB);
        rig.ui.reviews.direct.listed = vec!["agent".to_owned()];
        let mut continues = rig.first();
        let tickets = &rig.ui.reviews.tickets;
        let ticket = continues["ticket"].as_str().unwrap();
        let mut all = tickets.open("agent", ticket).unwrap();
        all.accept(earlier.to_owned(), Some("x"));
        continues["ticket"] = json!(tickets.issue("agent", &all).unwrap());
        let mut more = second(&continues);
        more["pullRequest"]["direct"] = json!(true);
        rig.propose("agent", more).unwrap();
        if let Some(must) = must {
            let why = rig.must_read();
            assert!(why.contains(must), "{why}");
        } else {
            assert!(rig.ask().1.continued.is_some());
        }
    }
}

/// The user has to see what becomes of the newest code.
#[test]
fn a_solved_conflict_is_read() {
    let mut rig = rig(GITHUB);
    rig.ui.reviews.direct.listed = vec!["agent".to_owned()];
    let continues = rig.first();
    let mut solved = second(&continues);
    solved["pullRequest"]["direct"] = json!(true);
    solved["changes"][0].as_object_mut().unwrap().remove("base");
    rig.propose("agent", solved).unwrap();
    let why = rig.must_read();
    assert!(why.contains("conflict"), "{why}");
}

#[test]
fn without_a_pull_request_it_is_read() {
    let mut off = listed();
    off.ui.reviews.pull_requests = false;
    let elsewhere = listed();
    let remote = "git@example.com:o/r.git";
    git(
        elsewhere.dir.path(),
        &["remote", "set-url", "origin", remote],
    );
    for mut rig in [off, elsewhere] {
        let _ = direct_review(&mut rig);
        let why = rig.must_read();
        assert!(why.contains(NO_PULL), "{why}");
    }
}

const NO_PULL: &str = "can't become a pull request";

/// Only what its plugin checked may go unread.
#[test]
fn other_changes_take_it_back() {
    let mut rig = listed();
    let id = direct_review(&mut rig);
    let mut other = direct("a.txt", &json!({}));
    let changes = other["changes"].take();
    rig.update(json!({ "review": id, "changes": changes }))
        .unwrap();
    assert_eq!(rig.next(), None);
    assert!(rig.waits());

    // With the question on the screen, its answer does nothing.
    let plan = json!({ "direct": true });
    rig.update(json!({ "review": id, "pullRequest": plan }))
        .unwrap();
    let (review, pull) = rig.ask();
    rig.update(json!({ "review": id, "changes": changes }))
        .unwrap();
    let refused = rig.ui.start_sending(review, pull);
    assert_eq!(refused, Err(REVIEW_CHANGED.to_owned()));
    // And its plugin can't ask again.
    rig.update(json!({ "review": id, "pullRequest": plan }))
        .unwrap();
    assert_eq!(rig.next(), None);
}

/// Its plugin checked its own text only.
#[test]
fn what_the_user_typed_is_read() {
    let mut rig = listed();
    let id = direct_review(&mut rig);
    let draft = rig.ui.reviews.draft_of(id, 0).unwrap();
    let rope = rig.editor.buffer(draft).unwrap().rope();
    let edit = Edit::new(ByteIdx(0), ByteIdx(3), "mine");
    let changes = ChangeSet::single(edit, rope).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    rig.editor.commit_buffer(draft, tx).unwrap();
    let why = rig.must_read();
    assert!(why.contains("you changed it"), "{why}");
}

/// What can't be looked at is no proof that nothing runs.
#[test]
fn a_manifest_that_cannot_be_read_means_reading() {
    let mut rig = listed();
    fs::create_dir(rig.dir.path().join("big")).unwrap();
    let manifest = rig.dir.path().join("big/Cargo.toml");
    fs::write(manifest, "#".repeat(300 * 1024)).unwrap();
    let _ = direct_review(&mut rig);
    let why = rig.must_read();
    assert!(why.contains("every Cargo.toml"), "{why}");
}

#[test]
fn the_question_knows_what_is_deleted() {
    let mut rig = listed();
    let gone = json!({ "pullRequest": { "direct": true },
        "changes": [{ "path": "a.txt", "delete": true }] });
    rig.propose("agent", gone).unwrap();
    let pull = rig.ask().1;
    assert_eq!(
        (&*pull.files, &*pull.deleted),
        (&["a.txt".to_owned()][..], &["a.txt".to_owned()][..])
    );
}

#[test]
fn who_started_to_read_is_not_asked() {
    let mut rig = listed();
    let id = direct_review(&mut rig);
    let session = rig.ui.reviews.store.get_mut(id).unwrap();
    session.files[0].hunks[0].decision = HunkDecision::Rejected;
    assert_eq!(rig.next(), None);
}

/// Nobody read it, so nothing of it counts as accepted.
#[test]
fn a_sending_that_failed_leaves_the_review_without_answers() {
    let mut rig = listed();
    let id = direct_review(&mut rig);
    let (review, pull) = rig.ask();
    let sending = rig.ui.start_sending(review, pull).unwrap();
    rig.end(sending, Err("no network".to_owned()));
    assert!(rig.waits());
    assert_eq!(rig.next(), None);
    // Its plugin may ask once more.
    let plan = json!({ "direct": true });
    rig.update(json!({ "review": id, "pullRequest": plan }))
        .unwrap();
    let _ = rig.ask();
}

#[test]
fn read_it_first_shows_the_review() {
    let mut rig = listed();
    let id = direct_review(&mut rig);
    let from = rig.editor.active_tab_id();
    let (review, _) = rig.ask();
    assert_eq!(rig.editor.active_tab_id(), from);
    rig.ui.show_review(review, &mut rig.editor);
    assert_eq!(Some(rig.editor.active_tab_id()), rig.ui.reviews.tab_of(id));
    assert!(rig.waits());
    assert_eq!(rig.ui.reviews.came_from(id), Some(from));
}
