//! Tests of a review that shows a list of texts (decision 0118).

use std::path::PathBuf;

use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::plugin::{
    ReviewFileChange, ReviewId, ReviewLayout, ReviewPullRequestPlan, ReviewUpdateParams,
};

use super::*;
use crate::external_plugins::review_actions::{ReviewCommand, TOGGLE_VIEW};

const HEADINGS: &str = "Note 1 of 2\nNote 2 of 2\n";
/// Each note has a blank line of its own and one after it.
const NOTES: &str = "Note 1 of 2\nLimits\n\nSearch for limits.\n\n\
                     Note 2 of 2\nTests\n\ncargo test day_spend\n";
const SECOND: usize = 6;

fn open() -> (PluginUi, EditorState, u64) {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let mut ui = PluginUi::default();
    let path = PathBuf::from("notes.txt");
    let id = ui.reviews.store.insert(ReviewSession {
        plugin: "agent".to_owned(),
        title: "Notes".to_owned(),
        list: Some("note".to_owned()),
        files: vec![ReviewFile::from_texts(path, None, None, HEADINGS, NOTES)],
        ..ReviewSession::default()
    });
    ui.reviews.open_view(&mut editor, id);
    let _ = ui.sync_reviews(&mut editor);
    (ui, editor, id)
}

fn go_to(ui: &mut PluginUi, editor: &mut EditorState, line: usize) {
    let at = editor.active_buffer().rope().line_to_char(line);
    editor.set_cursor(CharIdx(at));
    let _ = ui.sync_reviews(editor);
}

fn run(ui: &mut PluginUi, editor: &mut EditorState, id: &str) {
    assert_eq!(ui.review_command(id, "", editor), ReviewCommand::Done(None));
    let _ = ui.sync_reviews(editor);
}

/// Puts `text` in place of the lines from `first` up to `last`.
fn replace_lines(editor: &mut EditorState, first: usize, last: usize, text: &str) {
    let rope = editor.active_buffer().rope();
    let (from, to) = (rope.line_to_byte(first), rope.line_to_byte(last));
    let edit = Edit::new(ByteIdx(from), ByteIdx(to), text);
    let changes = ChangeSet::single(edit, rope).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_active(tx).unwrap();
}

fn file(ui: &PluginUi) -> &ReviewFile {
    &ui.reviews.store().sessions()[0].files[0]
}

fn drawn(editor: &EditorState) -> Vec<(usize, ListRow)> {
    let lines = editor.window_virtual_lines(editor.active_window().id);
    let rows = &lines.unwrap().list_rows;
    rows.iter().map(|(row, what)| (row.0, *what)).collect()
}

fn hints(ui: &PluginUi) -> Vec<(String, String)> {
    let keys = ListKeys {
        keep: "K".into(),
        leave: "L".into(),
        finish: "F".into(),
    };
    let session = &ui.reviews.store().sessions()[0];
    let shown = keys.shown(session, "note");
    shown.into_iter().map(|(k, d)| (k.to_owned(), d)).collect()
}

/// No diff on screen: one window, no added lines, and each heading with the
/// answer to its text.
#[test]
fn a_list_shows_its_texts_with_their_answers() {
    let (mut ui, mut editor, _) = open();
    let heading = |answer| ListRow::Heading(Some(answer));
    let waiting = heading(HunkDecision::Pending);
    let expected = [
        (0, waiting),
        (1, ListRow::Title),
        (5, waiting),
        (SECOND, ListRow::Title),
    ];
    assert_eq!(drawn(&editor), expected);
    let window = editor.active_window().id;
    let lines = editor.window_virtual_lines(window).unwrap();
    assert!(lines.row_kinds.is_empty() && lines.before.is_empty());

    run(&mut ui, &mut editor, ACCEPT_HUNK);
    assert_eq!(drawn(&editor)[0], (0, heading(HunkDecision::Accepted)));
    assert_eq!(drawn(&editor)[2], (5, waiting));

    let views = editor.tabs()[&editor.active_tab_id()].len();
    run(&mut ui, &mut editor, TOGGLE_VIEW);
    assert_eq!(
        editor.tabs()[&editor.active_tab_id()].len(),
        views,
        "a list has one view"
    );
}

/// Leaving a text out asks for no reason; the text the user rewrote keeps
/// its answer and is what the file gets.
#[test]
fn the_user_edits_a_text_keeps_it_and_leaves_the_other_out() {
    let (mut ui, mut editor, _) = open();
    run(&mut ui, &mut editor, ACCEPT_HUNK);
    replace_lines(&mut editor, 3, 4, "Search for spending.\n\nTwo parts.\n");
    let _ = ui.sync_reviews(&mut editor);
    let second = file(&ui).hunks[1].diff.new_start;
    // The heading stands for its text too.
    go_to(&mut ui, &mut editor, second - 1);
    run(&mut ui, &mut editor, REJECT_HUNK);

    let answers: Vec<_> = file(&ui).hunks.iter().map(|h| h.decision).collect();
    assert_eq!(answers, [HunkDecision::Accepted, HunkDecision::Rejected]);
    // The plugin is told which one, by the line after its heading.
    let left_out: Vec<_> = file(&ui).reasons.iter().collect();
    assert_eq!(left_out, [(&(2, 0), &String::new())]);
    assert_eq!(
        file(&ui).reconstruct_final_text(),
        "Note 1 of 2\nLimits\n\nSearch for spending.\n\nTwo parts.\n\nNote 2 of 2\n"
    );
}

/// Without its heading a text is no longer the one the user said yes to.
#[test]
fn a_text_whose_heading_is_gone_waits_again() {
    let (mut ui, mut editor, _) = open();
    go_to(&mut ui, &mut editor, SECOND);
    run(&mut ui, &mut editor, ACCEPT_HUNK);
    replace_lines(&mut editor, SECOND - 1, SECOND, "");
    let _ = ui.sync_reviews(&mut editor);
    let kept = |h: &ruvi_core::review::ReviewHunk| h.decision == HunkDecision::Accepted;
    assert!(!file(&ui).hunks.iter().any(kept));
}

#[test]
fn a_heading_with_no_text_left_has_no_answer() {
    let (mut ui, mut editor, _) = open();
    replace_lines(&mut editor, 1, 5, "");
    let _ = ui.sync_reviews(&mut editor);
    assert_eq!(drawn(&editor)[0], (0, ListRow::Heading(None)));
}

#[test]
fn the_keys_say_what_they_do_now() {
    let (mut ui, mut editor, _) = open();
    let words = |ui: &PluginUi| hints(ui).into_iter().map(|(_, d)| d).collect::<Vec<_>>();
    assert_eq!(
        words(&ui),
        ["keep this note", "finish, keeping none", "next note"]
    );
    run(&mut ui, &mut editor, ACCEPT_HUNK);
    assert_eq!(
        words(&ui),
        ["leave this note out", "finish, keeping 1", "next note"]
    );
    assert_eq!(spaced("<Space>hah"), "Space h a h");
    assert_eq!(spaced("<C-x>é<"), "Ctrl-x é <");
}

/// The keys that Ruvi registers by itself are found, and the name shown is the
/// list's and not the place of its file.
#[test]
fn the_users_keys_and_the_name_are_shown() {
    let (mut ui, editor, _) = open();
    let mut registry = KeymapRegistry::new();
    let features = crate::keymaps::Features {
        file_tree: None,
        terminal: false,
    };
    crate::keymaps::register_feature_defaults(&mut registry, features);
    ui.sync_list_keys(&registry);
    let (_, keys) = ui.reviews.list_keys.as_ref().unwrap();
    assert!(keys.keep.ends_with("h a h"), "{}", keys.keep);
    assert!(keys.leave.ends_with("h r h") && keys.finish.ends_with("h f"));
    assert_eq!(
        editor.unsaved_name(editor.active_buffer_id()),
        Some("Notes")
    );
}

#[test]
fn a_list_needs_a_name_and_deletes_nothing() {
    let params = |name: &str, delete| ReviewProposeParams {
        title: None,
        description: None,
        layout: ReviewLayout::Inline,
        list: Some(name.to_owned()),
        changes: vec![ReviewFileChange {
            path: Some("notes.txt".to_owned()),
            buffer: None,
            version: None,
            edits: Vec::new(),
            delete,
            base: None,
        }],
        pull_request: None,
    };
    assert_eq!(
        list_name(&params(" note ", false)).unwrap().unwrap(),
        "note"
    );
    assert!(list_name(&params(" ", false)).is_err());
    assert!(list_name(&params(&"n".repeat(MAX_LIST_NAME + 1), false)).is_err());
    assert!(list_name(&params("note", true)).is_err());
}

/// Its files are the plugin's own: none of them leaves the computer.
#[test]
fn a_list_never_becomes_a_pull_request() {
    let (mut ui, mut editor, id) = open();
    let plan = ReviewPullRequestPlan::default();
    let update = ReviewUpdateParams {
        review: ReviewId(id),
        description: None,
        changes: Vec::new(),
        pull_request: Some(plan.clone()),
    };
    assert!(
        ui.update_review("agent", &update, &mut editor, &[])
            .is_err()
    );
    let propose = ReviewProposeParams {
        title: None,
        description: None,
        layout: ReviewLayout::Inline,
        list: Some("note".to_owned()),
        changes: Vec::new(),
        pull_request: Some(plan),
    };
    assert!(list_name(&propose).is_err());
}

/// `]c` and `[c` move between the texts, though no diff is open.
#[test]
fn the_keys_of_a_change_go_from_text_to_text() {
    let (mut ui, mut editor, _) = open();
    let line = |editor: &EditorState| editor.cursor_row_byte_col().0.0;
    assert!(ui.review_step_file(&mut editor, true));
    assert_eq!(line(&editor), SECOND);
    assert!(!ui.review_step_file(&mut editor, true), "the last one");
    assert!(ui.review_step_file(&mut editor, false));
    assert_eq!(line(&editor), 1);
}
