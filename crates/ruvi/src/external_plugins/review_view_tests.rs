//! Tests of the review tab (decision 0031): the proposal is a draft the
//! user edits, the base is read-only, and closing the tab ends the review.

use std::path::PathBuf;

use ruvi_core::coords::{BufferRow, ByteIdx, CharIdx};
use ruvi_core::diff::DiffRowKind;
use ruvi_core::disk_base::DiskBase;
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewLayout, ReviewSession};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxError, TxOrigin};

use super::*;
use crate::external_plugins::host_ui::PluginUi;
use crate::external_plugins::review_actions::{
    ACCEPT_FILE, ACCEPT_HUNK, FINISH, REJECT_FILE_BECAUSE, REJECT_HUNK, REJECT_HUNK_BECAUSE,
    ReviewCommand, TOGGLE_VIEW,
};

const BEFORE: &str = "alpha\nbeta\ngamma\ndelta\nepsilon\n";
const AFTER: &str = "ALPHA\nbeta\ngamma\ndelta\nEPSILON\n";

fn session(files: &[(&str, &str, &str)]) -> ReviewSession {
    ReviewSession {
        plugin: "agent".to_owned(),
        title: "Turn".to_owned(),
        files: files
            .iter()
            .map(|(path, before, after)| {
                ReviewFile::from_texts(PathBuf::from(path), None, None, before, after)
            })
            .collect(),
        ..ReviewSession::default()
    }
}

/// A plugin UI with one review open in its tab, from a buffer tab.
fn open(files: &[(&str, &str, &str)]) -> (PluginUi, EditorState, u64) {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let mut ui = PluginUi::default();
    let id = ui.reviews.store.insert(session(files));
    ui.reviews.open_view(&mut editor, id);
    let _ = ui.sync_reviews(&mut editor);
    (ui, editor, id)
}

fn type_at_start(editor: &mut EditorState, text: &str) -> Result<(), TxError> {
    let rope = editor.active_buffer().rope();
    let changes = ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), text), rope).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_active(tx).map(|_| ())
}

fn move_to_line(editor: &mut EditorState, line: usize) {
    let rope = editor.active_buffer().rope();
    editor.set_cursor(CharIdx(rope.line_to_char(line)));
}

fn decisions(ui: &PluginUi, id: u64, file: usize) -> Vec<HunkDecision> {
    let session = ui.reviews.store.sessions().iter().find(|s| s.id == id);
    session.unwrap().files[file]
        .hunks
        .iter()
        .map(|h| h.decision)
        .collect()
}

/// The review opens in a tab of its own: the base on the left, read-only,
/// the proposal on the right as a draft, in diff mode, with the cursor on
/// the first change and the review bar under the windows.
#[test]
fn a_review_opens_in_a_tab_with_a_read_only_base_and_a_draft() {
    let (ui, editor, id) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    let tab = editor.active_tab_id();
    assert_eq!(ui.reviews.in_tab(tab), Some(id));
    assert_eq!(editor.tab_dock_rows(tab), REVIEW_BAR_ROWS);
    let windows = editor.tabs()[&tab].clone();
    assert_eq!(windows.len(), 2);
    let draft = editor.active_buffer_id();
    assert!(editor.is_draft(draft));
    assert_eq!(editor.active_buffer().rope().to_string(), AFTER);
    assert_eq!(editor.active_buffer().filetype(), Some("rust"));
    assert_eq!(editor.cursor_row_byte_col().0.0, 0);
    let base_win = windows.iter().find(|w| **w != editor.active_window().id);
    let base = editor.window(*base_win.unwrap()).unwrap().buffer_id;
    assert!(editor.is_scratch(base));
    assert_eq!(editor.buffer(base).unwrap().rope().to_string(), BEFORE);
    assert!(editor.active_window().diff_mode);
    let bar = ui.reviews.snapshot_in_tab(tab).unwrap();
    assert_eq!(bar.title, "Turn");
}

/// Editing the proposal reaches the review: the edited hunk keeps its
/// decision and is applied as edited; the draft is never written and
/// never dirty.
#[test]
fn the_user_edits_the_proposal_and_the_review_follows() {
    let (mut ui, mut editor, id) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    let done = ui.review_command(ACCEPT_HUNK, "", &mut editor);
    assert_eq!(done, ReviewCommand::Done(None));
    type_at_start(&mut editor, "// ").unwrap();
    assert!(!editor.active_buffer().is_dirty());
    assert!(editor.save_active(None, true).is_err());
    assert!(ui.sync_reviews(&mut editor));
    let session = ui.reviews.store.sessions()[0].clone();
    assert_eq!(session.files[0].after_lines[0], "// ALPHA");
    assert_eq!(decisions(&ui, id, 0)[0], HunkDecision::Accepted);
    assert_eq!(
        session.files[0].reconstruct_final_text(),
        "// ALPHA\nbeta\ngamma\ndelta\nepsilon\n"
    );
}

/// The hunk keys act on the hunk under the cursor; off every change they
/// say so and change nothing.
#[test]
fn hunk_keys_act_on_the_hunk_under_the_cursor() {
    let (mut ui, mut editor, id) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    move_to_line(&mut editor, 2);
    let _ = ui.sync_reviews(&mut editor);
    let off = ui.review_command(REJECT_HUNK, "", &mut editor);
    assert!(matches!(off, ReviewCommand::Done(Some(_))), "{off:?}");
    move_to_line(&mut editor, 4);
    let _ = ui.sync_reviews(&mut editor);
    let _ = ui.review_command(REJECT_HUNK_BECAUSE, "too wide", &mut editor);
    assert_eq!(
        decisions(&ui, id, 0),
        [HunkDecision::Pending, HunkDecision::Rejected]
    );
}

/// A reject key asks for the reason first; a rejection without one changes
/// nothing; the reason shows in the bar, an accept drops it, and finishing
/// sends each reason to the plugin with the hunk's base lines.
#[test]
fn a_rejection_needs_a_reason_and_the_plugin_gets_it() {
    let (mut ui, mut editor, id) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    let asked = ui.review_command(REJECT_HUNK, "", &mut editor);
    assert!(
        matches!(asked, ReviewCommand::AskReason { .. }),
        "{asked:?}"
    );
    let empty = ui.review_command(REJECT_HUNK_BECAUSE, " \u{1b} ", &mut editor);
    assert!(matches!(empty, ReviewCommand::Done(Some(_))), "{empty:?}");
    assert_eq!(decisions(&ui, id, 0), [HunkDecision::Pending; 2]);

    let _ = ui.review_command(REJECT_HUNK_BECAUSE, "keep the old name\u{7}", &mut editor);
    let tab = editor.active_tab_id();
    let bar = ui.reviews.snapshot_in_tab(tab).unwrap();
    assert_eq!(bar.active_reason.as_deref(), Some("keep the old name"));
    let _ = ui.review_command(ACCEPT_HUNK, "", &mut editor);
    assert_eq!(ui.reviews.snapshot_in_tab(tab).unwrap().active_reason, None);

    let _ = ui.review_command(REJECT_FILE_BECAUSE, "wrong file", &mut editor);
    assert_eq!(decisions(&ui, id, 0), [HunkDecision::Rejected; 2]);
    let _ = ui.review_command(FINISH, "", &mut editor);
    let notices = ui.take_notices();
    let reasons = &notices[0].params["applied"][0]["rejectionReasons"];
    assert_eq!(reasons[0]["baseLine"], 1);
    assert_eq!(reasons[0]["baseLines"], 1);
    assert_eq!(reasons[1]["baseLine"], 5);
    assert_eq!(reasons[1]["reason"], "wrong file");
}

/// Accepting a whole file asks first while a change of it was never under
/// the cursor; once every change was opened it accepts at once.
#[test]
fn accepting_a_file_with_unopened_changes_asks_first() {
    let (mut ui, mut editor, id) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    let asked = ui.review_command(ACCEPT_FILE, "", &mut editor);
    assert!(
        matches!(asked, ReviewCommand::ConfirmAcceptFile { unopened: 1, .. }),
        "{asked:?}"
    );
    assert_eq!(decisions(&ui, id, 0), [HunkDecision::Pending; 2]);
    move_to_line(&mut editor, 4);
    let _ = ui.sync_reviews(&mut editor);
    let done = ui.review_command(ACCEPT_FILE, "", &mut editor);
    assert_eq!(done, ReviewCommand::Done(None));
    assert_eq!(decisions(&ui, id, 0), [HunkDecision::Accepted; 2]);
}

/// `]c` past the last change of a file goes on to the next file, and `[c`
/// before the first back to the last change of the previous one.
#[test]
fn stepping_past_the_last_change_goes_to_the_next_file() {
    let files = [("a.rs", BEFORE, AFTER), ("b.rs", "one\n", "ONE\n")];
    let (mut ui, mut editor, _) = open(&files);
    assert!(ui.review_step_file(&mut editor, true));
    assert_eq!(editor.active_buffer().rope().to_string(), "ONE\n");
    assert!(!ui.review_step_file(&mut editor, true));
    assert!(ui.review_step_file(&mut editor, false));
    assert_eq!(editor.cursor_row_byte_col().0.0, 4);
}

/// Finishing closes the tab, deletes the review's buffers and returns to
/// the tab the review came from.
#[test]
fn finishing_closes_the_tab_and_its_buffers() {
    let (mut ui, mut editor, _) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    let tabs = editor.tabs().len();
    let draft = editor.active_buffer_id();
    let _ = ui.review_command(REJECT_FILE_BECAUSE, "no", &mut editor);
    let _ = ui.review_command(FINISH, "", &mut editor);
    assert_eq!(editor.tabs().len(), tabs - 1);
    assert!(editor.buffer(draft).is_none());
    assert_eq!(editor.active_buffer().rope().to_string(), "mine\n");
    assert_eq!(ui.reviews.store.sessions().len(), 0);
}

/// Closing a window of the review tab cancels the review: nothing is
/// applied and the plugin is told.
#[test]
fn closing_a_review_window_cancels_the_review() {
    let (mut ui, mut editor, _) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    editor.close_active_window().unwrap();
    assert!(ui.sync_reviews(&mut editor));
    assert_eq!(ui.reviews.store.sessions().len(), 0);
    let notices = ui.take_notices();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].params["decision"], "rejected");
}

/// The inline view closes the base window and draws the deleted lines
/// above the lines that replace them; back to side by side brings the base
/// window again, in diff mode.
#[test]
fn the_inline_view_draws_deleted_lines_between_the_proposal() {
    let (mut ui, mut editor, _) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    let tab = editor.active_tab_id();
    let _ = ui.review_command(TOGGLE_VIEW, "", &mut editor);
    let bar = ui.reviews.snapshot_in_tab(tab).unwrap();
    assert_eq!(bar.layout, ReviewLayout::SideBySide);
    assert!(!bar.recommended);
    let _ = ui.review_command(TOGGLE_VIEW, "", &mut editor);
    assert_eq!(editor.tabs()[&tab].len(), 1);
    assert!(!editor.active_window().diff_mode);
    assert!(editor.is_draft(editor.active_buffer_id()));
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let window = &snapshot.windows[0];
    let deleted: Vec<_> = window.virtual_lines[&BufferRow(0)]
        .iter()
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(deleted, ["alpha"]);
    assert_eq!(window.virtual_lines[&BufferRow(4)][0].text, "epsilon");
    assert_eq!(window.diff_highlights[&BufferRow(4)], DiffRowKind::Added);
    assert!(!ui.sync_reviews(&mut editor), "still open");
    assert_eq!(ui.reviews.store.sessions().len(), 1);

    let _ = ui.review_command(TOGGLE_VIEW, "", &mut editor);
    let bar = ui.reviews.snapshot_in_tab(tab).unwrap();
    assert!(bar.recommended);
    assert_eq!(bar.layout, ReviewLayout::SideBySide);
    assert_eq!(editor.tabs()[&tab].len(), 2);
    assert!(editor.active_window().diff_mode);
    assert!(
        editor
            .render_snapshot("NORMAL", None, None)
            .windows
            .iter()
            .all(|w| w.virtual_lines.is_empty())
    );
}

/// A plugin that asks for the inline view gets it; an edit of the proposal
/// moves the deleted lines with the hunks, and the hunk keys still work.
#[test]
fn an_inline_review_follows_edits_of_the_proposal() {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let mut ui = PluginUi::default();
    let mut proposed = session(&[("src/lib.rs", BEFORE, AFTER)]);
    proposed.layout = ReviewLayout::Inline;
    let id = ui.reviews.store.insert(proposed);
    ui.reviews.open_view(&mut editor, id);
    let _ = ui.sync_reviews(&mut editor);
    assert_eq!(editor.tabs()[&editor.active_tab_id()].len(), 1);
    type_at_start(&mut editor, "new\n").unwrap();
    assert!(ui.sync_reviews(&mut editor));
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let lines = &snapshot.windows[0].virtual_lines;
    assert_eq!(lines[&BufferRow(0)][0].text, "alpha");
    assert_eq!(lines[&BufferRow(5)][0].text, "epsilon");
    move_to_line(&mut editor, 5);
    let _ = ui.sync_reviews(&mut editor);
    let _ = ui.review_command(REJECT_HUNK_BECAUSE, "no", &mut editor);
    assert_eq!(decisions(&ui, id, 0)[1], HunkDecision::Rejected);
}

/// A file that can run on its own is written only after the user confirms
/// it; the question itself applies nothing. When the file changed on disk
/// there is nothing to confirm.
#[test]
fn finishing_asks_first_when_an_accepted_file_can_run() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("build.rs");
    std::fs::write(&path, BEFORE).unwrap();
    let (mut ui, mut editor, id) = open(&[(path.to_str().unwrap(), BEFORE, AFTER)]);
    let session = ui.reviews.store.active_mut().unwrap();
    session.root = path.parent().unwrap().to_path_buf();
    session.files[0].disk = Some(DiskBase::of(&ruvi_core::io::load_file(&path).unwrap()));
    let _ = ui.review_command(ACCEPT_HUNK, "", &mut editor);
    std::fs::write(&path, "mine\n").unwrap();
    let why = "Review not applied: build.rs changed on disk";
    assert_eq!(
        ui.review_command(FINISH, "", &mut editor),
        ReviewCommand::Done(Some(why.to_owned()))
    );
    std::fs::write(&path, BEFORE).unwrap();
    let asked = ui.review_command(FINISH, "", &mut editor);
    assert!(
        matches!(&asked, ReviewCommand::ConfirmFinish { files, .. }
            if files.len() == 1 && files[0].path == "build.rs"),
        "{asked:?}"
    );
    assert_eq!(ui.reviews.store.sessions().len(), 1);
    assert!(ui.take_notices().is_empty());
    // An answer that comes after the review is gone applies nothing.
    let here = ui.reviews.in_tab(editor.active_tab_id()).unwrap();
    ui.cancel_review(here, &mut editor);
    assert!(ui.finish_review(id, &mut editor).is_some());
}

/// One key must not end a review whose changes wait for an answer: the plugin
/// doesn't offer them again.
#[test]
fn finishing_asks_first_while_a_change_has_no_answer() {
    let (mut ui, mut editor, _) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    let _ = ui.review_command(REJECT_HUNK_BECAUSE, "no", &mut editor);
    let asked = ui.review_command(FINISH, "", &mut editor);
    let ReviewCommand::ConfirmFinish {
        answers, by_itself, ..
    } = asked
    else {
        panic!("no question: {asked:?}");
    };
    let answers = answers.unwrap();
    assert_eq!((answers.rejected, answers.pending), (1, 1));
    assert!(!by_itself);
    assert_eq!(ui.reviews.store.sessions().len(), 1);
}

/// With the change rejected there is nothing to ask.
#[test]
fn finishing_does_not_ask_about_a_rejected_file() {
    let (mut ui, mut editor, _) = open(&[("build.rs", BEFORE, AFTER)]);
    let _ = ui.review_command(REJECT_FILE_BECAUSE, "no", &mut editor);
    let done = ui.review_command(FINISH, "", &mut editor);
    assert_eq!(done, ReviewCommand::Done(None));
    assert_eq!(ui.reviews.store.sessions().len(), 0);
}

/// A file the user opened beside the review keeps its window, and its
/// unsaved changes, when the review ends.
#[test]
fn finishing_keeps_a_file_opened_beside_the_review() {
    let (mut ui, mut editor, _) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    let _ = ui.review_command(REJECT_FILE_BECAUSE, "no", &mut editor);
    let tab = editor.active_tab_id();
    editor.split_active(SplitAxis::Vertical, true);
    let notes = editor.open_text("notes", Some(PathBuf::from("/work/notes")));
    type_at_start(&mut editor, "my ").unwrap();
    let _ = ui.review_command(FINISH, "", &mut editor);
    assert_eq!(ui.reviews.store.sessions().len(), 0);
    let kept = editor.buffer(notes).unwrap();
    assert!(kept.is_dirty());
    assert_eq!(kept.rope().to_string(), "my notes");
    assert_eq!(editor.tabs()[&tab].len(), 1);
}

/// A file that goes shows its old text beside nothing, in every view, with
/// the cursor there, and neither side can be edited.
#[test]
fn a_deleted_file_shows_its_old_text_and_cannot_be_edited() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.rs");
    for text in [BEFORE, ""] {
        std::fs::write(&path, text).unwrap();
        let on_disk = ruvi_core::io::load_file(&path).unwrap();
        let mut review = session(&[("a.rs", BEFORE, AFTER)]);
        review.files[0] = ReviewFile::deletion_of(path.clone(), &on_disk);
        review.layout = ReviewLayout::Inline;
        let mut editor = EditorState::new();
        let mut ui = PluginUi::default();
        let id = ui.reviews.store.insert(review);
        ui.reviews.open_view(&mut editor, id);
        for _ in 0..3 {
            let _ = ui.sync_reviews(&mut editor);
            let tab = editor.active_tab_id();
            let bar = ui.reviews.snapshot_in_tab(tab).unwrap();
            assert_eq!(bar.layout, ReviewLayout::SideBySide);
            assert!(bar.files[0].deletes);
            assert_eq!(bar.active_decision, Some(HunkDecision::Pending));
            assert_eq!(editor.tabs()[&tab].len(), 2);
            assert_eq!(editor.active_buffer().rope().to_string(), text);
            assert!(type_at_start(&mut editor, "x").is_err());
            assert!(ui.reviews.toggle_view(&mut editor));
        }
        let draft = ui.reviews.draft_of(id, 0).unwrap();
        let _ = editor.switch_buffer(draft);
        assert!(type_at_start(&mut editor, "x").is_err());
    }
}
