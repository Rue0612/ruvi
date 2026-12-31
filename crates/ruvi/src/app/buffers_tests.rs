use std::path::Path;

use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use tempfile::tempdir;

use super::*;

/// An editor with one file open, which holds `text`.
fn open(dir: &Path, text: &str) -> (PathBuf, EditorState, ModalEngine, BufferId) {
    let path = dir.canonicalize().unwrap().join("a.txt");
    std::fs::write(&path, text).unwrap();
    let mut editor = EditorState::new();
    let id = editor.open_file(&path).unwrap();
    (path, editor, ModalEngine::new(), id)
}

fn insert(editor: &mut EditorState, text: &str) {
    let at = Edit::new(ByteIdx(0), ByteIdx(0), text);
    let changes = ChangeSet::single(at, editor.active_buffer().rope()).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_active(tx).unwrap();
}

#[test]
fn ruvis_own_save_is_no_change() {
    let dir = tempdir().unwrap();
    let (path, mut editor, mut modal, id) = open(dir.path(), "one\n");
    insert(&mut editor, "x");
    editor.save_active(None, false).unwrap();

    assert!(!file_changed(&path, id, &mut editor, &mut modal));

    // Typing goes on before the save is noticed.
    insert(&mut editor, "y");
    assert!(!file_changed(&path, id, &mut editor, &mut modal));
    assert_eq!(modal.status_message(), None);
}

#[test]
fn a_change_right_after_a_save_is_read() {
    let dir = tempdir().unwrap();
    let (path, mut editor, mut modal, id) = open(dir.path(), "one\n");
    insert(&mut editor, "x");
    editor.save_active(None, false).unwrap();
    std::fs::write(&path, "formatted\n").unwrap();

    assert!(file_changed(&path, id, &mut editor, &mut modal));
    assert_eq!(editor.active_buffer().rope().to_string(), "formatted\n");
}

#[test]
fn a_change_right_after_a_save_warns_about_unsaved_text() {
    let dir = tempdir().unwrap();
    let (path, mut editor, mut modal, id) = open(dir.path(), "one\n");
    editor.save_active(None, false).unwrap();
    insert(&mut editor, "x");
    std::fs::write(&path, "formatted\n").unwrap();

    assert!(file_changed(&path, id, &mut editor, &mut modal));
    assert_eq!(editor.active_buffer().rope().to_string(), "xone\n");
    assert!(modal.status_message().unwrap().contains("unsaved changes"));
}
