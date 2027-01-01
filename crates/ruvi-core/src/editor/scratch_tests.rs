//! Tests for scratch buffers and tab dock rows (decision 0022).

use std::path::PathBuf;

use super::super::{EditorState, TabId, WindowId};
use crate::coords::{ByteIdx, CharIdx};
use crate::tx::{ChangeSet, Edit, Transaction, TxError, TxOrigin};

fn insert(editor: &EditorState, text: &str) -> Transaction {
    let rope = editor.active_buffer().rope();
    let changes = ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), text), rope).unwrap();
    Transaction::new(changes, None, None, None, TxOrigin::User)
}

/// The user cannot change, undo, save or list a scratch buffer; its owner
/// writes it with `commit_scratch` and it never becomes dirty, so `:q`
/// never asks to save it.
#[test]
fn only_the_owner_changes_a_scratch_buffer_and_it_stays_clean() {
    let mut editor = EditorState::new();
    let id = editor.open_text("", Some(PathBuf::from("/tmp/x")));
    assert!(editor.set_scratch(id));
    assert!(editor.active_buffer().path().is_none());

    let tx = insert(&editor, "user");
    assert_eq!(editor.commit_active(tx), Err(TxError::NotModifiable));
    let tx = insert(&editor, "reply");
    editor.commit_scratch(id, tx).unwrap();
    assert_eq!(editor.active_buffer().rope().to_string(), "reply");
    assert!(!editor.active_buffer().is_dirty());
    assert_eq!(editor.undo_active().unwrap_err(), TxError::NotModifiable);
    assert!(editor.save_active(None, true).is_err());
    assert!(!editor.listed_buffer_ids().any(|b| b == id));
}

/// The user edits and undoes a draft like any buffer, but it never becomes
/// dirty, cannot be written anywhere (`:w`, `:w other`) and stays out of
/// buffer lists; deleting it forgets it.
#[test]
fn a_draft_is_edited_but_never_written() {
    let mut editor = EditorState::new();
    let id = editor.open_text("", Some(PathBuf::from("/tmp/x")));
    assert!(editor.set_draft(id));
    assert!(editor.is_draft(id));
    assert!(editor.active_buffer().path().is_none());

    let tx = insert(&editor, "edit");
    editor.commit_active(tx).unwrap();
    assert_eq!(editor.active_buffer().rope().to_string(), "edit");
    assert!(!editor.active_buffer().is_dirty());
    editor.undo_active().unwrap();
    assert_eq!(editor.active_buffer().rope().to_string(), "");
    assert!(!editor.active_buffer().is_dirty());
    editor.redo_active().unwrap();
    assert!(!editor.active_buffer().is_dirty());
    assert!(editor.save_active(None, true).is_err());
    let elsewhere = std::env::temp_dir().join("ruvi-draft-never-written");
    assert!(editor.save_active(Some(&elsewhere), true).is_err());
    assert!(!elsewhere.exists());
    assert!(!editor.listed_buffer_ids().any(|b| b == id));
    editor.delete_buffer(id, true).unwrap();
    assert!(!editor.is_draft(id));
}

/// Lists skip scratch buffers; deleting one forgets it.
#[test]
fn listing_skips_scratch_and_delete_forgets_it() {
    let mut editor = EditorState::new();
    let a = editor.open_text("a", Some(PathBuf::from("/tmp/a")));
    let scratch = editor.open_text("s", None);
    let b = editor.open_text("b", Some(PathBuf::from("/tmp/b")));
    editor.set_scratch(scratch);
    assert_eq!(editor.listed_buffer_ids().collect::<Vec<_>>(), [a, b]);
    editor.delete_buffer(scratch, true).unwrap();
    assert!(!editor.is_scratch(scratch));
}

/// Dock rows shrink the active tab's window area and only that tab's.
#[test]
fn dock_rows_shrink_only_their_tab() {
    let mut editor = EditorState::new();
    let first = editor.active_tab_id();
    let (_, _, full) = editor.compute_tab_layout(80, 24);
    assert!(editor.set_tab_dock_rows(first, 3));
    assert!(!editor.set_tab_dock_rows(first, 3));
    let (_, _, docked) = editor.compute_tab_layout(80, 24);
    assert_eq!(docked.height, full.height - 3);
    let _ = editor.new_tab();
    let (_, _, other) = editor.compute_tab_layout(80, 24);
    assert!(editor.switch_tab(first));
    let (_, _, back) = editor.compute_tab_layout(80, 24);
    assert_eq!(back.height + 3, other.height);
    assert!(editor.set_tab_dock_rows(first, 0));
    assert_eq!(editor.tab_dock_rows(first), 0);
}

/// A tab's label names it on the tabline in place of its buffer's name
/// (`[No Name]` for a transcript or draft), until it is taken off; a tab
/// that does not exist is refused.
#[test]
fn tab_label_replaces_the_buffer_name_on_the_tabline() {
    let mut editor = EditorState::new();
    let tab = editor.new_tab();
    let label_of = |editor: &EditorState| {
        let tabs = editor.tab_snapshots();
        tabs.iter().find(|t| t.id == tab).unwrap().label.clone()
    };
    assert_eq!(label_of(&editor), "[No Name]");
    assert!(editor.set_tab_label(tab, Some("Chat demo-1".to_owned())));
    assert_eq!(label_of(&editor), "Chat demo-1");
    assert!(editor.set_tab_label(tab, None));
    assert_eq!(label_of(&editor), "[No Name]");
    assert!(!editor.set_tab_label(TabId(u64::MAX), None));
}

/// A transcript window shows no line numbers, sign column or fold column;
/// other windows keep theirs, and an unknown window is refused.
#[test]
fn hide_window_gutter_only_touches_that_window() {
    let mut editor = EditorState::new();
    let first = editor.active_window().id;
    let _ = editor.new_tab();
    let transcript = editor.active_window().id;
    assert!(editor.hide_window_gutter(transcript));
    let options = &editor.window(transcript).unwrap().options;
    assert!(!options.number && !options.relativenumber);
    assert!(!options.signcolumn && !options.foldcolumn);
    assert!(editor.window(first).unwrap().options.number);
    assert!(!editor.hide_window_gutter(WindowId(u64::MAX)));
}

/// A file shown from a transcript window (`editor/open` in a new tab, `:e`)
/// gets the configured gutter back; the transcript itself stays bare, also in
/// a split of it and after a config reload.
#[test]
fn a_transcript_window_passes_no_bare_gutter_to_other_buffers() {
    let mut editor = EditorState::new();
    let transcript_buffer = editor.open_text("transcript\n", None);
    let other = editor.open_text("fn main() {}\n", None);
    assert_ne!(transcript_buffer, other);
    editor.switch_buffer(transcript_buffer);
    assert!(editor.hide_window_gutter(editor.active_window().id));
    let gutter = |editor: &EditorState| {
        let o = &editor.active_window().options;
        (o.number, o.relativenumber, o.signcolumn, o.foldcolumn)
    };
    let defaults = crate::editor::WindowOptions::default();
    let configured = (
        defaults.number,
        defaults.relativenumber,
        defaults.signcolumn,
        defaults.foldcolumn,
    );
    let bare = (false, false, false, false);

    let _ = editor.tab_split_active();
    assert_eq!(gutter(&editor), bare);
    editor.apply_options_to_all_windows(defaults.tabstop, &defaults);
    assert_eq!(gutter(&editor), bare);
    editor.switch_buffer(other);
    assert_eq!(gutter(&editor), configured);
}

/// The owner's new text keeps the cursor on its line, or on the line that
/// took its place, and starts a new undo history. Files are never rewritten.
#[test]
fn a_rewritten_draft_keeps_the_cursor_on_its_line() {
    let mut editor = EditorState::new();
    let file = editor.open_text("mine\n", None);
    assert!(editor.rewrite_unsaved(file, "x\n").is_err());
    let draft = editor.add_unsaved("a\nb\ncc\nd\n");
    assert!(editor.set_draft(draft));
    assert!(editor.switch_buffer(draft));
    for (row, text, now) in [
        (2, "0\na\nb\ncc\nd\n", (3, 1)),
        (3, "0\na\nb\nc\nd\n", (3, 0)),
        (4, "0\na\n", (1, 0)),
    ] {
        let at = editor.active_buffer().rope().line_to_char(row);
        editor.set_cursor(CharIdx(at + usize::from(row < 4)));
        editor.rewrite_unsaved(draft, text).unwrap();
        assert_eq!(editor.active_buffer().rope().to_string(), text);
        let (at_row, col) = editor.cursor_row_byte_col();
        assert_eq!((at_row.0, col), now, "{text:?}");
        assert!(!editor.active_buffer().can_undo());
    }
    editor.rewrite_unsaved(draft, "").unwrap();
    assert_eq!(editor.cursor(), CharIdx(0));
}

/// `:w` gives such a draft back instead of writing a file. Until then the
/// user's changes count as unsaved.
#[test]
fn a_returned_draft_goes_back_to_its_owner() {
    let mut editor = EditorState::new();
    let draft = editor.add_unsaved("a\n");
    assert!(editor.set_returned_draft(draft));
    assert!(editor.set_unsaved_name(draft, Some("A text".to_owned())));
    assert!(editor.switch_buffer(draft));
    editor.commit_active(insert(&editor, "b")).unwrap();
    assert!(editor.active_buffer().is_dirty());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("b");
    assert!(editor.save_active(Some(&file), false).is_err() && !file.exists());
    assert_eq!(editor.take_returned(), None);
    editor.save_active(None, false).unwrap();
    assert!(!editor.active_buffer().is_dirty());
    assert_eq!(editor.take_returned(), Some(draft));
    assert_eq!(editor.take_returned(), None);
}
