//! Deleting a file through a review: only the finish step does it, into the
//! trash, and only a file that is what the review showed (decision 0029).
//! The trash of these tests is another name in the same folder.

use std::fs;
use std::path::{Path, PathBuf};

use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::review::HunkDecision;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::jsonrpc::error_codes::INVALID_PARAMS;
use ruvi_protocols::plugin::{
    BufferRef, PERMISSION_DENIED, ReviewDecision, ReviewFileChange, ReviewId, ReviewProposeParams,
    ReviewUpdateParams, STALE_VERSION,
};
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

use super::super::PluginReviews;
use super::{Trash, going_files};
use crate::external_plugins::roots::Root;

const TEXT: &str = "one\ntwo\n";
const TRASHED: &str = "trashed";
/// A file the trash of the tests refuses.
const STUCK: &str = "stuck.rs";

fn fake_trash(path: &Path) -> Result<(), String> {
    if path.ends_with(STUCK) {
        return Err("no room".to_owned());
    }
    fs::rename(path, path.with_extension(TRASHED)).map_err(|e| e.to_string())
}

struct Rig {
    dir: TempDir,
    editor: EditorState,
    reviews: PluginReviews,
}

fn params(changes: &Value) -> ReviewProposeParams {
    serde_json::from_value(json!({ "changes": changes })).unwrap()
}

fn delete(path: &str) -> Value {
    json!({ "path": path, "delete": true })
}

fn write(path: &str) -> Value {
    let at = json!({ "line": 0, "col": 0 });
    json!({ "path": path, "edits": [{ "start": at, "end": at, "text": "NEW\n" }] })
}

impl Rig {
    fn new(files: &[&str]) -> Self {
        let dir = tempdir().unwrap();
        for file in files {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, TEXT).unwrap();
        }
        let reviews = PluginReviews {
            trash: Trash(fake_trash),
            ..PluginReviews::default()
        };
        Self {
            dir,
            editor: EditorState::new(),
            reviews,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(name)
    }

    fn propose(&mut self, changes: &Value) -> Result<u64, ResponseError> {
        let roots = [Root::at_real(self.dir.path().to_path_buf())];
        let (params, editor) = (params(changes), &mut self.editor);
        let opened = self.reviews.propose("agent", &params, editor, &roots)?;
        Ok(opened.review.0)
    }

    /// Proposes `changes` and answers `decision` to all of them.
    fn answered(&mut self, changes: &Value, decision: HunkDecision) -> u64 {
        let id = self.propose(changes).unwrap();
        self.answer(decision);
        id
    }

    fn answer(&mut self, decision: HunkDecision) {
        let files = &mut self.reviews.store_mut().active_mut().unwrap().files;
        for hunk in files.iter_mut().flat_map(|file| &mut file.hunks) {
            hunk.decision = decision;
        }
    }

    /// Finishing review `id` is refused with `why`, and the review stays.
    #[track_caller]
    fn refused(&mut self, id: u64, why: &str) {
        let err = self.reviews.finish(id, &mut self.editor).unwrap_err();
        assert_eq!((err.code, err.message.as_str()), (STALE_VERSION, why));
        assert!(self.reviews.tab_of(id).is_some());
    }

    fn open(&mut self, name: &str) -> BufferId {
        self.editor.open_file(&self.path(name)).unwrap();
        self.editor.active_buffer_id()
    }

    fn is_there(&self, name: &str) -> bool {
        self.path(name).exists()
    }
}

#[test]
fn an_accepted_deletion_goes_to_the_trash_when_the_review_finishes() {
    let mut rig = Rig::new(&["old.rs", "kept.rs"]);
    let open = rig.open("old.rs");
    let changes = json!([delete("old.rs"), write("kept.rs")]);
    let id = rig.answered(&changes, HunkDecision::Accepted);
    assert!(rig.is_there("old.rs"), "nothing goes before the end");
    let session = rig.reviews.store().active().unwrap();
    assert_eq!(going_files(session), ["old.rs"]);
    let done = rig.reviews.finish(id, &mut rig.editor).unwrap().params;
    assert_eq!(done.decision, ReviewDecision::Accepted);
    let deleted: Vec<_> = done.applied.iter().map(|file| file.deleted).collect();
    assert_eq!(deleted, [true, false]);
    assert_eq!(done.applied[0].buffer, None);
    assert!(!rig.is_there("old.rs"));
    let trashed = fs::read_to_string(rig.path("old.trashed")).unwrap();
    assert_eq!(trashed, TEXT);
    assert!(rig.editor.buffer(open).is_none(), "its buffer closes");
    assert_eq!(rig.reviews.trashed, [rig.path("old.rs")]);
}

#[test]
fn a_rejected_or_unanswered_deletion_changes_nothing() {
    for decision in [HunkDecision::Rejected, HunkDecision::Pending] {
        let mut rig = Rig::new(&["old.rs"]);
        let id = rig.answered(&json!([delete("old.rs")]), decision);
        let done = rig.reviews.finish(id, &mut rig.editor).unwrap().params;
        assert!(rig.is_there("old.rs"));
        assert!(!done.applied.iter().any(|file| file.deleted));
        assert_eq!(rig.reviews.trashed, [""; 0].map(PathBuf::from));
    }
}

/// A file that is not what the review showed stays, and so does everything
/// else the review would have written.
#[test]
fn a_file_that_changed_since_is_never_deleted() {
    let mut rig = Rig::new(&["old.rs", "other.rs"]);
    let changes = json!([write("other.rs"), delete("old.rs")]);
    let id = rig.answered(&changes, HunkDecision::Accepted);
    fs::write(rig.path("old.rs"), "one\ntwo\nmine\n").unwrap();
    rig.refused(id, "old.rs changed on disk; reject it to apply the rest");
    assert_eq!(fs::read_to_string(rig.path("other.rs")).unwrap(), TEXT);
    fs::remove_file(rig.path("old.rs")).unwrap();
    rig.refused(
        id,
        "old.rs was already deleted; reject it to apply the rest",
    );
}

#[test]
fn a_file_with_unsaved_changes_is_never_deleted() {
    let mut rig = Rig::new(&["old.rs"]);
    rig.open("old.rs");
    let id = rig.answered(&json!([delete("old.rs")]), HunkDecision::Accepted);
    let tab = rig.editor.tab_order()[0];
    assert!(rig.editor.switch_tab(tab));
    let rope = rig.editor.active_buffer().rope();
    let mine = ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), "mine"), rope).unwrap();
    let mine = Transaction::new(mine, None, None, None, TxOrigin::User);
    rig.editor.commit_active(mine).unwrap();
    rig.refused(id, "old.rs has unsaved changes");
    assert!(rig.is_there("old.rs"));
    let err = rig.propose(&json!([delete("old.rs")])).unwrap_err();
    assert_eq!(err.code, STALE_VERSION);
}

#[test]
fn a_file_git_ignores_is_never_deleted() {
    let mut rig = Rig::new(&["notes.txt"]);
    let git = std::process::Command::new("git")
        .args(["init", "--quiet"])
        .arg(rig.dir.path())
        .status();
    assert!(git.unwrap().success());
    fs::write(rig.path(".gitignore"), "*.txt\n").unwrap();
    let id = rig.answered(&json!([delete("notes.txt")]), HunkDecision::Accepted);
    rig.refused(id, "notes.txt is ignored by Git, so Git has no copy of it");
    assert!(rig.is_there("notes.txt"));
}

#[cfg(unix)]
#[test]
fn no_link_leads_to_what_is_deleted() {
    use std::os::unix::fs::symlink;

    let mut rig = Rig::new(&["src/a.rs", "real/b.rs"]);
    let outside = tempdir().unwrap();
    fs::write(outside.path().join("a.rs"), TEXT).unwrap();
    symlink(outside.path(), rig.path("out")).unwrap();
    symlink("real", rig.path("linked")).unwrap();
    symlink("real/b.rs", rig.path("b.rs")).unwrap();
    for path in ["out/a.rs", "linked/b.rs", "b.rs", "src/../real/b.rs"] {
        let err = rig.propose(&json!([delete(path)])).unwrap_err();
        assert_eq!(err.code, PERMISSION_DENIED, "{path}: {err:?}");
    }
    // The folder becomes a link after the review opened.
    let id = rig.answered(&json!([delete("src/a.rs")]), HunkDecision::Accepted);
    fs::rename(rig.path("src"), rig.path("src2")).unwrap();
    symlink(outside.path(), rig.path("src")).unwrap();
    let why = "src/a.rs is now behind a link";
    rig.refused(id, why);
    assert!(outside.path().join("a.rs").exists());
}

#[test]
fn a_deletion_is_only_a_path_that_exists() {
    let mut rig = Rig::new(&["old.rs", "folder/a.rs"]);
    let mut with_edits = write("old.rs");
    with_edits["delete"] = json!(true);
    let open = rig.open("old.rs");
    let buffer = json!({ "buffer": BufferRef(open.0), "delete": true });
    for change in [with_edits, buffer, delete("folder")] {
        let err = rig.propose(&json!([change])).unwrap_err();
        assert_eq!(err.code, INVALID_PARAMS, "{change}");
    }
    assert!(rig.propose(&json!([delete("missing.rs")])).is_err());
    let outside = rig.propose(&json!([delete("../old.rs")])).unwrap_err();
    assert_eq!(outside.code, PERMISSION_DENIED);
}

/// When the trash refuses a file, the review stays open, says what is gone,
/// and finishing again goes on from there.
#[test]
fn finishing_again_goes_on_after_the_trash_refused() {
    let mut rig = Rig::new(&["old.rs", STUCK]);
    let changes = json!([delete("old.rs"), delete(STUCK)]);
    let id = rig.answered(&changes, HunkDecision::Accepted);
    rig.refused(
        id,
        "stuck.rs can't go to the trash (no room); reject it to apply the rest; \
         already in the trash: old.rs",
    );
    assert!(!rig.is_there("old.rs"));
    assert!(rig.is_there(STUCK));
    // The plugin's next version of the review can't bring it back.
    let changes: Vec<ReviewFileChange> = params(&json!([delete(STUCK)])).changes;
    let update = ReviewUpdateParams {
        review: ReviewId(id),
        description: None,
        changes,
        pull_request: None,
    };
    let roots = [Root::at_real(rig.dir.path().to_path_buf())];
    let updated = rig
        .reviews
        .update("agent", &update, &mut rig.editor, &roots);
    updated.unwrap();
    rig.reviews.trash = Trash(|path| fs::remove_file(path).map_err(|e| e.to_string()));
    let done = rig.reviews.finish(id, &mut rig.editor).unwrap().params;
    assert!(done.applied.iter().all(|file| file.deleted), "{done:?}");
    assert_eq!(done.applied.len(), 2);
    assert_eq!(done.decision, ReviewDecision::Accepted);
}

/// A plugin can put a Git directory in the folder's place after proposing.
#[test]
fn a_folder_that_became_gits_is_not_changed() {
    for change in [write("store/x.rs"), delete("store/x.rs")] {
        let mut rig = Rig::new(&["store/x.rs"]);
        let id = rig.answered(&json!([change]), HunkDecision::Accepted);
        for name in ["store/HEAD", "store/commondir"] {
            fs::write(rig.path(name), "").unwrap();
        }
        rig.refused(id, "store/x.rs belongs to Git: a review can't change it");
        assert_eq!(fs::read_to_string(rig.path("store/x.rs")).unwrap(), TEXT);
    }
}
