use std::fs;
use std::path::PathBuf;

use super::*;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, TxOrigin};

/// An editor with the files `names` on disk, none open.
fn editor_with(names: &[&str]) -> (EditorState, tempfile::TempDir, Vec<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let files = names
        .iter()
        .map(|name| {
            let path = dir.path().join(name);
            fs::write(&path, format!("{name}\n")).unwrap();
            path
        })
        .collect();
    (EditorState::new(), dir, files)
}

/// Each tab's label, the preview one between brackets.
fn tabs(editor: &EditorState) -> Vec<String> {
    editor
        .tab_snapshots()
        .into_iter()
        .map(|tab| {
            if tab.preview {
                format!("({})", tab.label)
            } else {
                tab.label
            }
        })
        .collect()
}

fn type_text(editor: &mut EditorState) {
    let changes = ChangeSet::single(
        Edit::new(ByteIdx(0), ByteIdx(0), "x"),
        editor.active_buffer().rope(),
    )
    .unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_active(tx).unwrap();
}

#[test]
fn the_next_file_looked_at_takes_over_the_preview_tab() {
    let (mut editor, _dir, files) = editor_with(&["a", "b", "c"]);
    let first = editor.open_file(&files[0]).unwrap();
    assert_eq!(tabs(&editor), ["(a)"]);
    editor.open_file(&files[1]).unwrap();
    editor.open_file(&files[2]).unwrap();
    assert_eq!(tabs(&editor), ["(c)"]);
    assert!(editor.buffer(first).is_none(), "the old preview is closed");
}

#[test]
fn an_edited_file_keeps_its_tab_also_after_undo() {
    let (mut editor, _dir, files) = editor_with(&["a", "b", "c"]);
    let a = editor.open_file(&files[0]).unwrap();
    type_text(&mut editor);
    assert!(!editor.is_preview(a));
    editor.undo_active().unwrap();
    editor.open_file(&files[1]).unwrap();
    editor.open_file(&files[2]).unwrap();
    assert_eq!(tabs(&editor), ["a", "(c)"]);
}

#[test]
fn a_pinned_file_keeps_its_tab() {
    let (mut editor, _dir, files) = editor_with(&["a", "b"]);
    let a = editor.open_file(&files[0]).unwrap();
    assert!(editor.pin(a));
    assert!(!editor.pin(a), "already pinned");
    editor.open_file(&files[1]).unwrap();
    assert_eq!(tabs(&editor), ["a", "(b)"]);
}

#[test]
fn the_preview_tab_is_taken_over_from_another_tab_in_its_place() {
    let (mut editor, _dir, files) = editor_with(&["a", "b", "c", "d"]);
    let a = editor.open_file(&files[0]).unwrap();
    editor.pin(a);
    editor.open_file(&files[1]).unwrap();
    let c = editor.open_file_hidden(&files[2]).unwrap();
    editor.go_to_tab_of(c);
    assert_eq!(tabs(&editor), ["a", "(b)", "c"]);
    let _ = editor.go_to_buffer(a);
    editor.open_file(&files[3]).unwrap();
    assert_eq!(tabs(&editor), ["a", "(d)", "c"]);
    assert!(editor.tab_snapshots()[1].active);
}

#[test]
fn splitting_the_preview_keeps_it() {
    let (mut editor, _dir, files) = editor_with(&["a", "b"]);
    editor.open_file(&files[0]).unwrap();
    editor.split_active(SplitAxis::Vertical, true);
    editor.open_file(&files[1]).unwrap();
    assert_eq!(tabs(&editor), ["a", "(b)"]);
}

#[test]
fn closing_the_preview_tab_and_opening_again_makes_a_new_preview() {
    let (mut editor, _dir, files) = editor_with(&["a", "b", "c"]);
    let a = editor.open_file(&files[0]).unwrap();
    editor.pin(a);
    editor.open_file(&files[1]).unwrap();
    editor.close_tab().unwrap();
    editor.open_file(&files[2]).unwrap();
    assert_eq!(tabs(&editor), ["a", "(c)"]);
}
