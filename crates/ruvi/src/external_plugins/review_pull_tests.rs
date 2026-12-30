use std::fs;
use std::path::Path;
use std::process::Command;

use ruvi_core::disk_base::DiskBase;
use ruvi_core::pull_request::Tickets;
use ruvi_core::review::HunkDecision;
use ruvi_protocols::plugin::{
    ReviewDecision, ReviewProposeParams, ReviewUpdateParams, STALE_VERSION,
};
use serde_json::{Value, json};

use super::super::review_actions::{ACCEPT_HUNK, FINISH, QUIT, SET_TITLE};
use super::*;

const BEFORE: &str = "one\ntwo\nthree\nfour\nfive\n";
const AFTER: &str = "ONE\ntwo\nthree\nfour\nFIVE\n";

struct Rig {
    dir: tempfile::TempDir,
    /// What makes the tickets, outside the project.
    key: tempfile::TempDir,
    ui: PluginUi,
    editor: EditorState,
    review: u64,
}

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

/// A review of one file in a project whose remote is `remote`: its first
/// change accepted and the second one not.
fn rig(remote: &str) -> Rig {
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
    Rig {
        dir,
        key,
        ui,
        editor,
        review,
    }
}

const GITHUB: &str = "git@github.com:o/r.git";

impl Rig {
    fn command(&mut self, id: &str, args: &str) -> ReviewCommand {
        self.ui.review_command(id, args, &mut self.editor)
    }

    fn asked(&mut self, id: &str, args: &str) -> (ReviewAt, PullRequest) {
        match self.command(id, args) {
            ReviewCommand::ConfirmFinish {
                review,
                pull: Some(pull),
                ..
            } => (review, *pull),
            other => panic!("{other:?}"),
        }
    }

    fn sending(&mut self) -> Sending {
        let (review, pull) = self.asked(FINISH, "");
        self.ui.start_sending(review, pull).unwrap()
    }

    fn end(&mut self, sending: Sending, result: Result<Sent, String>) {
        let end = SendEnd {
            review: sending.review,
            pull: sending.pull,
            result,
        };
        self.ui.sending_ended(&end, &mut self.editor);
    }

    fn is_open(&self) -> bool {
        !self.ui.reviews.store().sessions().is_empty()
    }

    fn on_disk(&self) -> String {
        fs::read_to_string(self.dir.path().join("a.txt")).unwrap()
    }
}

#[test]
fn a_review_that_arrived_ends_and_leaves_the_files_alone() {
    let mut rig = rig(GITHUB);
    let sending = rig.sending();
    assert_eq!(sending.pull.to.repository, "o/r");
    assert_eq!(sending.pull.to.base, "main");
    assert_eq!(sending.pull.files, ["a.txt"]);
    // Only what was accepted leaves.
    assert_eq!(sending.pull.waiting, 1);
    assert_eq!(sending.changes.len(), 1);
    assert_eq!(sending.changes[0].before, BEFORE);
    let after = BEFORE.replace("one", "ONE");
    assert_eq!(sending.changes[0].after.as_deref(), Some(&*after));

    // Nothing changes it on the way.
    let busy = ReviewCommand::Done(Some(IS_BEING_SENT.to_owned()));
    for id in [FINISH, QUIT, ACCEPT_HUNK, SET_TITLE] {
        assert_eq!(rig.command(id, "x"), busy);
    }

    let sent = Sent {
        branch: "ruvi/review".to_owned(),
        commit: "abc".to_owned(),
        joined: Vec::new(),
    };
    rig.end(sending, Ok(sent));
    assert!(!rig.is_open());
    assert_eq!(rig.on_disk(), BEFORE);
    let params = &rig.ui.resolved[0].params;
    assert_eq!(params.decision, ReviewDecision::Partial);
    let file = &params.applied[0];
    assert_eq!((file.accepted_hunks, file.rejected_hunks), (1, 1));
    assert_eq!(file.text.as_deref(), Some(&*after));
    let pull = params.pull_request.as_ref().unwrap();
    assert_eq!((&*pull.branch, &*pull.base), ("ruvi/review", "main"));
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

#[test]
fn the_title_is_the_users() {
    let mut rig = rig(GITHUB);
    assert_eq!(rig.asked(FINISH, "").1.title, "Review");
    let (_, pull) = rig.asked(SET_TITLE, " Count \u{202e}the lines ");
    assert_eq!(pull.title, "Count <U+202E>the lines");
    assert_eq!(rig.asked(FINISH, "").1.title, pull.title);
    // A plugin's title is one readable line too.
    rig.ui.reviews.titles.clear();
    let session = rig.ui.reviews.store.get_mut(rig.review).unwrap();
    session.title = " two\nlines\u{202e} ".to_owned();
    assert_eq!(rig.asked(FINISH, "").1.title, "two<U+000A>lines<U+202E>");
    let session = rig.ui.reviews.store.get_mut(rig.review).unwrap();
    session.title.clear();
    assert_eq!(rig.asked(FINISH, "").1.title, "Update a.txt");
    let empty = rig.command(SET_TITLE, "  ");
    assert_eq!(empty, ReviewCommand::Done(Some(NEEDS_TITLE.to_owned())));
}

#[test]
fn a_question_about_an_older_review_sends_nothing() {
    let mut rig = rig(GITHUB);
    let (review, pull) = rig.asked(FINISH, "");
    rig.ui.reviews.store.get_mut(rig.review).unwrap().revision += 1;
    let refused = rig.ui.start_sending(review, pull);
    assert_eq!(refused, Err(REVIEW_CHANGED.to_owned()));
}

/// Without a place on GitHub, a review ends as it always did.
#[test]
fn other_reviews_only_change_the_files() {
    let applied = BEFORE.replace("one", "ONE");
    let mut elsewhere = rig("git@example.com:o/r.git");
    assert_eq!(elsewhere.command(FINISH, ""), ReviewCommand::Done(None));
    assert_eq!(elsewhere.on_disk(), applied);

    let mut off = rig(GITHUB);
    off.ui.reviews.pull_requests = false;
    assert_eq!(off.command(FINISH, ""), ReviewCommand::Done(None));
    assert_eq!(off.on_disk(), applied);

    // Neither text without a file nor a list of texts has a place in a commit,
    // and nothing accepted makes none.
    let odd: [fn(&mut ReviewSession); 3] = [
        |session| session.files[0].disk = None,
        |session| session.list = Some("note".to_owned()),
        |session| session.files[0].hunks[0].decision = HunkDecision::Rejected,
    ];
    for change in odd {
        let mut draft = rig(GITHUB);
        change(draft.ui.reviews.store.get_mut(draft.review).unwrap());
        assert!(draft.ui.pull_request(draft.review).is_none());
    }
}

/// The pull request of a finished review.
pub(crate) fn a_pull_request() -> PullRequest {
    rig(GITHUB).asked(FINISH, "").1
}

impl Rig {
    fn roots(&self) -> Vec<Root> {
        vec![Root::at_real(self.dir.path().canonicalize().unwrap())]
    }

    fn propose(&mut self, plugin: &str, params: Value) -> Result<u64, ResponseError> {
        let params: ReviewProposeParams = serde_json::from_value(params).unwrap();
        let roots = self.roots();
        let result = self
            .ui
            .propose_review(plugin, &params, &mut self.editor, &roots)?;
        self.review = result.review.0;
        Ok(self.review)
    }

    fn update(&mut self, params: Value) -> Result<(), ResponseError> {
        let params: ReviewUpdateParams = serde_json::from_value(params).unwrap();
        let roots = self.roots();
        self.ui
            .update_review("agent", &params, &mut self.editor, &roots)
    }

    /// Accepts all of the last review and shows it.
    fn accept_all(&mut self) {
        let session = self.ui.reviews.store.get_mut(self.review).unwrap();
        for file in &mut session.files {
            for hunk in &mut file.hunks {
                hunk.decision = HunkDecision::Accepted;
            }
        }
        let review = self.review;
        self.ui.reviews.show(&mut self.editor, review, 0, Some(0));
    }

    /// Sends the first review; what `continues` takes then.
    fn first(&mut self) -> Value {
        let sending = self.sending();
        let sent = Sent {
            branch: "ruvi/review".to_owned(),
            commit: "abc".to_owned(),
            joined: Vec::new(),
        };
        self.end(sending, Ok(sent));
        let params = &self.ui.resolved[0].params;
        let pull = params.pull_request.as_ref().unwrap();
        // As if one before it had brought a second file.
        let tickets = &self.ui.reviews.tickets;
        let mut all = tickets.open("agent", &pull.ticket).unwrap();
        all.accept("gone.txt".to_owned(), Some("old\n"));
        let ticket = tickets.issue("agent", &all).unwrap();
        json!({ "branch": pull.branch, "commit": pull.commit, "ticket": ticket })
    }
}

/// The first line of `a.txt` once more, on what the first review accepted.
fn second(continues: &Value) -> Value {
    let base = BEFORE.replace("one", "ONE");
    json!({
        "title": "Tab",
        "pullRequest": { "continues": continues, "title": "More" },
        "changes": [
            { "path": "a.txt", "base": { "text": base }, "edits": [{
                "start": { "line": 0, "col": 3 }, "end": { "line": 0, "col": 3 },
                "text": "!" }] },
            { "path": "gone.txt", "base": { "text": "old\n" }, "delete": true },
            { "path": "new.txt", "base": {}, "edits": [{
                "start": { "line": 0, "col": 0 }, "end": { "line": 0, "col": 0 },
                "text": "new\n" }] },
        ]
    })
}

#[test]
fn a_second_review_starts_from_the_pull_request() {
    let mut rig = rig(GITHUB);
    let continues = rig.first();
    // What the user has there meanwhile doesn't count.
    fs::write(rig.dir.path().join("a.txt"), "mine\n").unwrap();
    rig.propose("agent", second(&continues)).unwrap();
    rig.accept_all();
    let sending = rig.sending();
    assert_eq!(sending.pull.title, "More");
    assert_eq!(
        sending.pull.continued.as_ref().unwrap().branch,
        "ruvi/review"
    );
    let texts = sending.changes.iter();
    let texts: Vec<_> = texts
        .map(|change| (&*change.before, change.after.as_deref()))
        .collect();
    let base = BEFORE.replace("one", "ONE");
    let after = BEFORE.replace("one", "ONE!");
    assert_eq!(
        texts,
        [
            (&*base, Some(&*after)),
            ("old\n", None),
            ("", Some("new\n"))
        ]
    );
    let sent = Sent {
        branch: "ruvi/review".to_owned(),
        commit: "def".to_owned(),
        joined: Vec::new(),
    };
    rig.end(sending, Ok(sent));
    let applied = &rig.ui.resolved[1].params.applied;
    assert_eq!(applied[0].text.as_deref(), Some(&*after));
    assert!(applied[1].deleted && applied[1].text.is_none());
    assert_eq!(rig.on_disk(), "mine\n");
}

/// Its changes are made on code that the folder doesn't have.
#[test]
fn a_second_review_never_changes_the_files() {
    let mut rig = rig(GITHUB);
    let continues = rig.first();
    rig.propose("agent", second(&continues)).unwrap();
    rig.accept_all();
    rig.ui.reviews.pull_requests = false;
    let ReviewCommand::Done(Some(why)) = rig.command(FINISH, "") else {
        panic!("it finished");
    };
    assert!(why.contains("continues a pull request"), "{why}");
    assert!(rig.is_open());
    assert_eq!(rig.on_disk(), BEFORE);
}

#[test]
fn only_the_branches_of_the_same_plugin_go_on() {
    let mut rig = rig(GITHUB);
    let continues = rig.first();
    let code = |result: Result<u64, ResponseError>| result.unwrap_err().code;
    // Another plugin's, or a name that Ruvi didn't give.
    assert_eq!(
        code(rig.propose("other", second(&continues))),
        PULL_REQUEST_REFUSED
    );
    for (key, value) in [
        ("branch", "main"),
        ("branch", "ruvi/theirs"),
        ("commit", "abcd"),
    ] {
        let mut other = continues.clone();
        other[key] = json!(value);
        assert_eq!(
            code(rig.propose("agent", second(&other))),
            PULL_REQUEST_REFUSED
        );
    }
    // Another repository, no repository, or turned off.
    let root = rig.dir.path().to_owned();
    for remote in ["git@github.com:o/other.git", "git@example.com:o/r.git"] {
        git(&root, &["remote", "set-url", "origin", remote]);
        assert_eq!(
            code(rig.propose("agent", second(&continues))),
            PULL_REQUEST_REFUSED
        );
    }
    git(&root, &["remote", "set-url", "origin", GITHUB]);
    rig.ui.reviews.pull_requests = false;
    assert_eq!(
        code(rig.propose("agent", second(&continues))),
        PULL_REQUEST_REFUSED
    );
    rig.ui.reviews.pull_requests = true;

    // A text that the user never accepted, in a new review or an open one.
    let mut other = second(&continues);
    other["changes"][0]["base"]["text"] = json!(BEFORE);
    assert_eq!(
        code(rig.propose("agent", other.clone())),
        PULL_REQUEST_REFUSED
    );
    let id = rig.propose("agent", second(&continues)).unwrap();
    let changes = other["changes"].take();
    let refused = rig.update(json!({ "review": id, "changes": changes }));
    assert_eq!(refused.unwrap_err().code, PULL_REQUEST_REFUSED);
    rig.ui.reviews.store.remove(id);

    // A text to start from needs a pull request that has it.
    let mut alone = second(&continues);
    alone["pullRequest"] = json!({});
    let refused = code(rig.propose("agent", alone));
    assert!(refused != PULL_REQUEST_REFUSED && refused != STALE_VERSION);
    assert!(!rig.is_open());
}

/// The agent writes what it did after its review opened.
#[test]
fn an_update_can_bring_only_the_pull_request() {
    let mut rig = rig(GITHUB);
    let id = rig.review;
    let part = |line: usize| {
        json!({ "text": format!("Line {line}."),
        "target": { "file": "a.txt", "line": line } })
    };
    let plan = json!({ "title": "Better lines",
        "body": [{ "text": "All of it." }, part(0), part(4)] });
    rig.update(json!({ "review": id, "pullRequest": plan }))
        .unwrap();
    // The answers stay, and what was rejected is not told.
    let (_, pull) = rig.asked(FINISH, "");
    assert_eq!(pull.title, "Better lines");
    assert_eq!(pull.body, "All of it.\n\nLine 0.");
    // The user's title wins.
    assert_eq!(rig.asked(SET_TITLE, "Mine").1.title, "Mine");
    assert!(rig.update(json!({ "review": id })).is_err());

    let plan = json!({ "offer": false });
    rig.update(json!({ "review": id, "pullRequest": plan }))
        .unwrap();
    assert!(rig.ui.pull_request(id).is_none());
    assert_eq!(rig.command(FINISH, ""), ReviewCommand::Done(None));
    assert_eq!(rig.on_disk(), BEFORE.replace("one", "ONE"));
}

/// Each ticket stands for all that was accepted, not only in the last review.
#[test]
fn a_third_review_starts_from_what_the_first_one_brought() {
    let mut rig = rig(GITHUB);
    let continues = rig.first();
    let mut only_new = second(&continues);
    only_new["changes"].as_array_mut().unwrap().remove(0);
    rig.propose("agent", only_new).unwrap();
    rig.accept_all();
    let sending = rig.sending();
    let sent = Sent {
        branch: "ruvi/review-2".to_owned(),
        commit: "def".to_owned(),
        joined: Vec::new(),
    };
    rig.end(sending, Ok(sent));
    let pull = rig.ui.resolved[1].params.pull_request.as_ref().unwrap();
    let all = rig.ui.reviews.tickets.open("agent", &pull.ticket).unwrap();
    assert_eq!((&*all.branch, &*all.commit), ("ruvi/review-2", "def"));
    assert!(all.accepted("a.txt", &BEFORE.replace("one", "ONE")));
    assert!(all.accepted("new.txt", "new\n") && !all.accepted("gone.txt", "old\n"));
}

/// Plugins can read the project that Ruvi keeps its own files in.
#[test]
fn a_project_that_holds_the_key_has_no_pull_requests() {
    let mut rig = rig(GITHUB);
    let continues = rig.first();
    let inside = rig.dir.path().join("state/key");
    fs::create_dir(rig.dir.path().join("state")).unwrap();
    fs::copy(rig.key.path().join("state/key"), &inside).unwrap();
    rig.ui.reviews.tickets = Tickets::new(inside);
    let refused = rig.propose("agent", second(&continues)).unwrap_err();
    assert_eq!(refused.code, PULL_REQUEST_REFUSED);
}

/// With Ruvi opened in a folder of the project, its files are still named and
/// judged from the root, as they are on GitHub.
#[test]
fn files_are_named_from_the_root_of_the_project() {
    let mut rig = rig(GITHUB);
    let root = rig.dir.path().canonicalize().unwrap();
    let folder = root.join(".github/workflows");
    fs::create_dir_all(&folder).unwrap();
    let session = rig.ui.reviews.store.get_mut(rig.review).unwrap();
    session.root = root.join(".github");
    session.files[0].path = folder.join("x.yml");
    fs::rename(root.join("a.txt"), folder.join("x.yml")).unwrap();
    let asked = rig.command(FINISH, "");
    let ReviewCommand::ConfirmFinish { files, pull, .. } = asked else {
        panic!("{asked:?}");
    };
    assert_eq!(pull.unwrap().files, [".github/workflows/x.yml"]);
    assert_eq!(files[0].path, ".github/workflows/x.yml");
}
