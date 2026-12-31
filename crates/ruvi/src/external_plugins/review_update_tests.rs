//! `review/update` on real files: the review changes in its own tab and the
//! user's work on it stays.

use std::path::{Path, PathBuf};

use ruvi_core::coords::ByteIdx;
use ruvi_core::coords::CharIdx;
use ruvi_core::review::HunkDecision::{self, Accepted, Pending};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::plugin::{Position, ReviewId, ReviewProposeParams, STALE_VERSION, TextEdit};

use super::*;
use crate::external_plugins::host_ui::PluginUi;
use crate::external_plugins::review_actions::{ACCEPT_FILE, ACCEPT_HUNK, FINISH, ReviewCommand};

const BEFORE: &str = "a\nb\nc\nd\ne\n";
const AFTER: &str = "A\nb\nc\nd\nE\n";
/// The user's file once other work that touches it was accepted.
const MOVED: &str = "top\na\nb\nc\nd\ne\n";
const MOVED_AFTER: &str = "top\nA\nb\nc\nd\nE\n";

/// The whole of `path`, now `old`, becomes `new`.
fn change(path: &Path, old: &str, new: &str) -> ReviewFileChange {
    let end = Position {
        line: old.lines().count(),
        col: 0,
    };
    ReviewFileChange {
        path: Some(path.display().to_string()),
        buffer: None,
        version: None,
        delete: false,
        edits: vec![TextEdit {
            start: Position { line: 0, col: 0 },
            end,
            text: new.to_owned(),
        }],
        base: None,
    }
}

fn update(changes: Vec<ReviewFileChange>) -> ReviewUpdateParams {
    ReviewUpdateParams {
        review: ReviewId(1),
        description: None,
        changes,
        pull_request: None,
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    editor: EditorState,
    ui: PluginUi,
}

impl Fixture {
    /// Review 1, of `x.rs`, behind the user's tab.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("x.rs"), BEFORE).unwrap();
        let mut fx = Self {
            _dir: dir,
            editor: EditorState::new(),
            ui: PluginUi::default(),
            root,
        };
        fx.editor.open_text("mine\n", None);
        let params = ReviewProposeParams {
            title: None,
            description: None,
            layout: ruvi_protocols::plugin::ReviewLayout::SideBySide,
            changes: vec![change(&fx.file("x.rs"), BEFORE, AFTER)],
            pull_request: None,
            list: None,
        };
        let roots = [Root::at_real(fx.root.clone())];
        fx.ui
            .propose_review("agent", &params, &mut fx.editor, &roots)
            .unwrap();
        let _ = fx.ui.take_announcement();
        fx
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn go_to_review(&mut self) {
        let tab = self.ui.reviews.tab_of(1).unwrap();
        assert!(self.editor.switch_tab(tab));
        let _ = self.ui.sync_reviews(&mut self.editor);
    }

    fn update(&mut self, changes: Vec<ReviewFileChange>) -> Result<(), ResponseError> {
        let roots = [Root::at_real(self.root.clone())];
        self.ui
            .update_review("agent", &update(changes), &mut self.editor, &roots)
    }

    /// Other work is accepted into `x.rs`, and the plugin joins again.
    fn move_file(&mut self) {
        let path = self.file("x.rs");
        std::fs::write(&path, MOVED).unwrap();
        self.update(vec![change(&path, MOVED, MOVED_AFTER)])
            .unwrap();
    }

    fn cursor_to(&mut self, line: usize) {
        let at = self.editor.active_buffer().rope().line_to_char(line);
        self.editor.set_cursor(CharIdx(at));
        let _ = self.ui.sync_reviews(&mut self.editor);
    }

    fn run(&mut self, command: &str) -> ReviewCommand {
        self.ui.review_command(command, "", &mut self.editor)
    }

    fn decisions(&self, file: usize) -> Vec<HunkDecision> {
        let session = &self.ui.reviews.store().sessions()[0];
        session.files[file]
            .hunks
            .iter()
            .map(|h| h.decision)
            .collect()
    }
}

/// Without the update the finish is refused; with it, what the user accepted
/// is applied to the file as it is now.
#[test]
fn an_updated_review_applies_to_the_changed_file() {
    let mut fx = Fixture::new();
    fx.go_to_review();
    assert_eq!(fx.run(ACCEPT_HUNK), ReviewCommand::Done(None));
    let path = fx.file("x.rs");
    std::fs::write(&path, MOVED).unwrap();
    assert!(matches!(fx.run(FINISH), ReviewCommand::Done(Some(_))));

    fx.move_file();
    assert_eq!(fx.decisions(0), [Accepted, Pending]);
    assert!(fx.ui.take_announcement().is_some());
    let ReviewCommand::ConfirmFinish { review, .. } = fx.run(FINISH) else {
        panic!("one change has no answer");
    };
    assert_eq!(fx.ui.confirm_finish(review, &mut fx.editor), None);
    let applied = std::fs::read_to_string(&path).unwrap();
    assert_eq!(applied, "top\nA\nb\nc\nd\ne\n");
}

/// What the user accepted goes only where they read it.
#[test]
fn an_accepted_line_is_not_applied_elsewhere() {
    let mut fx = Fixture::new();
    let path = fx.file("x.rs");
    fx.update(vec![change(&path, BEFORE, "a\nnew\nb\nc\nd\ne\n")])
        .unwrap();
    fx.go_to_review();
    fx.cursor_to(1);
    assert_eq!(fx.run(ACCEPT_HUNK), ReviewCommand::Done(None));
    assert_eq!(fx.decisions(0), [Accepted]);
    fx.update(vec![change(&path, BEFORE, "a\nb\nc\nd\nnew\ne\n")])
        .unwrap();
    assert_eq!(fx.decisions(0), [Pending]);
}

/// The tab, the windows and the line under the cursor stay; the old text is
/// not one `u` away; both sides show the new texts.
#[test]
fn the_view_stays_where_it_was() {
    let mut fx = Fixture::new();
    fx.go_to_review();
    fx.cursor_to(4);
    let (window, draft) = (fx.editor.active_window().id, fx.editor.active_buffer_id());
    let tab = fx.editor.active_tab_id();
    fx.move_file();
    assert_eq!(fx.editor.active_tab_id(), tab);
    assert_eq!(fx.editor.active_window().id, window);
    assert_eq!(fx.editor.active_buffer_id(), draft);
    assert_eq!(fx.editor.active_buffer().rope().to_string(), MOVED_AFTER);
    assert_eq!(fx.editor.cursor_row_byte_col().0.0, 5);
    assert!(!fx.editor.active_buffer().can_undo());
    assert!(!fx.editor.active_buffer().is_dirty());
    let base = fx.editor.tabs()[&tab].iter().find(|w| **w != window);
    let base = fx.editor.window(*base.unwrap()).unwrap().buffer_id;
    assert_eq!(fx.editor.buffer(base).unwrap().rope().to_string(), MOVED);
}

/// The user is elsewhere: nothing moves and no message shows.
#[test]
fn an_update_behind_disturbs_nobody() {
    let mut fx = Fixture::new();
    let (tab, buffer) = (fx.editor.active_tab_id(), fx.editor.active_buffer_id());
    let added = fx.file("new.rs");
    let path = fx.file("x.rs");
    std::fs::write(&path, MOVED).unwrap();
    fx.update(vec![
        change(&added, "", "fn n() {}\n"),
        change(&path, MOVED, MOVED_AFTER),
    ])
    .unwrap();
    assert_eq!(fx.editor.active_tab_id(), tab);
    assert_eq!(fx.editor.active_buffer_id(), buffer);
    assert_eq!(fx.ui.take_announcement(), None);
    let files = &fx.ui.reviews.store().sessions()[0].files;
    assert_eq!(files.len(), 2);
    assert_eq!((&files[0].path, &files[1].path), (&path, &added));
}

/// The user's edit of the proposal survives, also as the text on screen.
#[test]
fn an_edited_proposal_keeps_the_edit() {
    let mut fx = Fixture::new();
    fx.go_to_review();
    let rope = fx.editor.active_buffer().rope();
    let edit = Edit::new(ByteIdx(1), ByteIdx(1), " mine");
    let changes = ChangeSet::single(edit, rope).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    fx.editor.commit_active(tx).unwrap();
    fx.move_file();
    let text = fx.editor.active_buffer().rope().to_string();
    assert_eq!(text, "top\nA mine\nb\nc\nd\nE\n");
}

/// A file the update leaves out keeps its place with nothing to accept, and
/// a refused update changes nothing.
#[test]
fn a_file_left_out_stays_and_a_refused_update_changes_nothing() {
    let mut fx = Fixture::new();
    fx.go_to_review();
    let _ = fx.run(ACCEPT_HUNK);
    let mut stale = change(&fx.file("x.rs"), BEFORE, AFTER);
    let open = fx.editor.add_unsaved(BEFORE);
    stale.buffer = Some(ruvi_protocols::plugin::BufferRef(open.0));
    stale.version = Some(99);
    let err = fx.update(vec![stale]).unwrap_err();
    assert_eq!(err.code, STALE_VERSION);
    assert!(fx.update(Vec::new()).is_err());
    assert_eq!(fx.decisions(0), [Accepted, Pending]);

    let added = fx.file("new.rs");
    fx.update(vec![change(&added, "", "fn n() {}\n")]).unwrap();
    assert_eq!(fx.decisions(0), []);
    assert_eq!(fx.decisions(1), [Pending]);
    let text = fx.editor.active_buffer().rope().to_string();
    assert_eq!(text, BEFORE);
}

/// Only the plugin that owns the review updates it.
#[test]
fn another_plugin_cannot_update_the_review() {
    let mut fx = Fixture::new();
    let params = update(vec![change(&fx.file("x.rs"), BEFORE, "evil\n")]);
    let roots = [Root::at_real(fx.root.clone())];
    let done = fx
        .ui
        .update_review("other", &params, &mut fx.editor, &roots);
    assert!(done.is_err());
    assert_eq!(fx.decisions(0), [Pending, Pending]);
}

/// A yes to a question asked before the update accepts nothing after it: the
/// user was asked about other changes.
#[test]
fn a_question_from_before_the_update_is_void() {
    let mut fx = Fixture::new();
    fx.go_to_review();
    let ReviewCommand::ConfirmAcceptFile { review, file, .. } = fx.run(ACCEPT_FILE) else {
        panic!("one change was never opened");
    };
    fx.move_file();
    assert!(fx.ui.accept_review_file(review, file).is_some());
    assert!(fx.ui.confirm_finish(review, &mut fx.editor).is_some());
    assert_eq!(fx.decisions(0), [Pending, Pending]);
    // The change the cursor was on before still counts as seen.
    let again = fx.run(ACCEPT_FILE);
    assert!(
        matches!(again, ReviewCommand::ConfirmAcceptFile { unopened: 1, .. }),
        "{again:?}"
    );
}
