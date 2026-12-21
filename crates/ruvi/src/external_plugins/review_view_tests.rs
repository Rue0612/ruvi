//! Tests of the review tab (decision 0031): the proposal is a draft the
//! user edits, the base is read-only, and closing the tab ends the review.

use std::path::PathBuf;

use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxError, TxOrigin};

use super::*;
use crate::external_plugins::host_ui::PluginUi;
use crate::external_plugins::review_actions::{
    ACCEPT_FILE, ACCEPT_HUNK, FINISH, REJECT_HUNK, ReviewCommand,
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
    let done = ui.review_command(ACCEPT_HUNK, &mut editor);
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
    let off = ui.review_command(REJECT_HUNK, &mut editor);
    assert!(matches!(off, ReviewCommand::Done(Some(_))), "{off:?}");
    move_to_line(&mut editor, 4);
    let _ = ui.sync_reviews(&mut editor);
    let _ = ui.review_command(REJECT_HUNK, &mut editor);
    assert_eq!(
        decisions(&ui, id, 0),
        [HunkDecision::Pending, HunkDecision::Rejected]
    );
}

/// Accepting a whole file asks first while a change of it was never under
/// the cursor; once every change was opened it accepts at once.
#[test]
fn accepting_a_file_with_unopened_changes_asks_first() {
    let (mut ui, mut editor, id) = open(&[("src/lib.rs", BEFORE, AFTER)]);
    let asked = ui.review_command(ACCEPT_FILE, &mut editor);
    assert!(
        matches!(asked, ReviewCommand::ConfirmAcceptFile { unopened: 1, .. }),
        "{asked:?}"
    );
    assert_eq!(decisions(&ui, id, 0), [HunkDecision::Pending; 2]);
    move_to_line(&mut editor, 4);
    let _ = ui.sync_reviews(&mut editor);
    let done = ui.review_command(ACCEPT_FILE, &mut editor);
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
    let _ = ui.review_command(FINISH, &mut editor);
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
