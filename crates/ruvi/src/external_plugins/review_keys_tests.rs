//! Keys of the plugin review screen: hunk motions, decisions, apply and
//! cancel, and the `review/resolved` notifications they queue.

use std::fs;
use std::path::PathBuf;

use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{
    Position, ReviewDecision, ReviewFileChange, ReviewLayout, ReviewProposeParams,
    ReviewResolvedParams, TextEdit, methods,
};
use tempfile::{TempDir, tempdir};

use super::super::host_ui::PluginUi;
use super::ReviewKeyOutcome;

fn press(code: KeyCode) -> KeyPress {
    KeyPress::new(code, KeyModifiers::default())
}

fn chars(ui: &mut PluginUi, editor: &mut EditorState, keys: &str) -> ReviewKeyOutcome {
    let mut last = ReviewKeyOutcome::NotHandled;
    for ch in keys.chars() {
        last = ui.handle_review_key(press(KeyCode::Char(ch)), editor);
    }
    last
}

fn replace_line(line: usize, text: &str) -> TextEdit {
    TextEdit {
        start: Position { line, col: 0 },
        end: Position { line, col: 3 },
        text: text.to_owned(),
    }
}

/// A file with two separate lines changed, so the review has two hunks.
fn proposed(ui: &mut PluginUi) -> (TempDir, PathBuf, EditorState) {
    let dir = tempdir().unwrap();
    let path = dir.path().join("lib.rs");
    fs::write(&path, "one\ntwo\nsix\nten\nend\n").unwrap();
    let editor = EditorState::new();
    let params = ReviewProposeParams {
        title: Some("Fix".into()),
        description: None,
        layout: ReviewLayout::SideBySide,
        changes: vec![ReviewFileChange {
            path: Some(path.display().to_string()),
            buffer: None,
            version: None,
            edits: vec![replace_line(0, "ONE"), replace_line(4, "END")],
        }],
    };
    let roots = [dir.path().to_path_buf()];
    ui.reviews
        .propose("agent", &params, &editor, &roots)
        .unwrap();
    ui.reviews.store_mut().set_active(1);
    (dir, path, editor)
}

fn resolved(ui: &mut PluginUi) -> ReviewResolvedParams {
    let notices = ui.take_notices();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].plugin, "agent");
    assert_eq!(notices[0].method, methods::REVIEW_RESOLVED);
    serde_json::from_value(notices[0].params.clone()).unwrap()
}

#[test]
fn keys_pass_through_when_no_review_is_open() {
    let mut ui = PluginUi::default();
    let mut editor = EditorState::new();
    assert_eq!(
        chars(&mut ui, &mut editor, "a"),
        ReviewKeyOutcome::NotHandled
    );
}

#[test]
fn accepting_one_hunk_and_applying_writes_only_that_hunk() {
    let mut ui = PluginUi::default();
    let (_dir, path, mut editor) = proposed(&mut ui);
    // Accept the first hunk, move with `]c`, reject the second.
    assert_eq!(
        chars(&mut ui, &mut editor, "a]cr"),
        ReviewKeyOutcome::Handled
    );
    let session = ui.reviews.store().active().unwrap();
    assert_eq!(session.active_hunk, 1);
    // A key the review does not use is still taken, so nothing behind it moves.
    assert_eq!(chars(&mut ui, &mut editor, "x"), ReviewKeyOutcome::Handled);
    assert_eq!(
        ui.handle_review_key(press(KeyCode::Enter), &mut editor),
        ReviewKeyOutcome::Handled
    );
    assert!(ui.reviews.store().active().is_none());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "ONE\ntwo\nsix\nten\nend\n"
    );
    let params = resolved(&mut ui);
    assert_eq!(params.decision, ReviewDecision::Partial);
    assert_eq!(params.applied[0].accepted_hunks, 1);
    assert_eq!(params.applied[0].rejected_hunks, 1);
}

#[test]
fn q_cancels_without_touching_the_file() {
    let mut ui = PluginUi::default();
    let (_dir, path, mut editor) = proposed(&mut ui);
    chars(&mut ui, &mut editor, "Av");
    assert_eq!(
        ui.reviews.store().active().unwrap().layout,
        ruvi_core::review::ReviewLayout::Inline
    );
    chars(&mut ui, &mut editor, "q");
    assert!(ui.reviews.store().active().is_none());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "one\ntwo\nsix\nten\nend\n"
    );
    assert_eq!(resolved(&mut ui).decision, ReviewDecision::Rejected);
}

#[test]
fn hunk_motion_needs_both_keys() {
    let mut ui = PluginUi::default();
    let (_dir, _path, mut editor) = proposed(&mut ui);
    // `]` followed by something other than `c` moves nothing.
    chars(&mut ui, &mut editor, "]x");
    assert_eq!(ui.reviews.store().active().unwrap().active_hunk, 0);
    chars(&mut ui, &mut editor, "]c[c");
    assert_eq!(ui.reviews.store().active().unwrap().active_hunk, 0);
    chars(&mut ui, &mut editor, "]c");
    assert_eq!(ui.reviews.store().active().unwrap().active_hunk, 1);
}
