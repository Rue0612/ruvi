use std::fs;
use std::path::PathBuf;

use super::*;
use crate::breakpoints::{Breakpoint, BreakpointKind};
use crate::coords::{ByteIdx, CharIdx};
use crate::tx::{Transaction, TxOrigin};

fn rows(editor: &EditorState) -> Vec<(PathBuf, usize)> {
    let points = editor.breakpoints();
    points
        .iter()
        .map(|p| (p.path.to_path_buf(), p.row))
        .collect()
}

fn insert(editor: &mut EditorState, at: usize, text: &str) {
    let cursor = editor.cursor();
    let id = editor.active_buffer_id();
    let buffer = editor.buffer_mut(id).unwrap();
    let edits = vec![crate::tx::Edit::new(ByteIdx(at), ByteIdx(at), text)];
    let changes = crate::tx::ChangeSet::from_sorted_edits(edits).unwrap();
    let tx = Transaction::new(changes, Some(cursor), Some(cursor), None, TxOrigin::User);
    buffer.commit(tx).unwrap();
}

#[test]
fn toggling_adds_and_removes_the_breakpoint_of_the_cursor_line() {
    let mut editor = EditorState::new();
    assert!(!editor.toggle_breakpoint(), "a buffer without a file");
    let path = PathBuf::from("/nowhere/f.rs");
    editor.open_text("a\nb\nc\n", Some(path.clone()));
    editor.set_cursor(CharIdx(2));
    assert!(editor.toggle_breakpoint());
    assert_eq!(rows(&editor), [(path, 1)]);
    assert!(editor.toggle_breakpoint());
    assert_eq!(rows(&editor), []);
}

#[test]
fn breakpoints_follow_edits_and_undo() {
    let mut editor = EditorState::new();
    let path = PathBuf::from("/nowhere/f.rs");
    editor.open_text("a\nb\nc\n", Some(path.clone()));
    editor.set_cursor(CharIdx(2));
    editor.toggle_breakpoint();
    insert(&mut editor, 0, "new\n");
    assert_eq!(rows(&editor), [(path.clone(), 2)]);
    let id = editor.active_buffer_id();
    editor.buffer_mut(id).unwrap().undo().unwrap();
    assert_eq!(rows(&editor), [(path, 1)]);
}

#[test]
fn breakpoints_outlive_a_closed_file_and_follow_a_rename() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (dir.path().join("a.rs"), dir.path().join("b.rs"));
    fs::write(&old, "a\nb\n").unwrap();
    let mut editor = EditorState::new();
    editor.open_file(&old).unwrap();
    let point = Breakpoint {
        condition: Some("b == 3".to_owned()),
        ..Breakpoint::default()
    };
    let id = editor.active_buffer_id();
    editor.set_breakpoint(id, 1, Some(point.clone()));
    editor.drop_buffer(id);
    assert_eq!(rows(&editor), [(old.clone(), 1)]);
    fs::rename(&old, &new).unwrap();
    editor.rename_open_buffer_path(&old, &new);
    assert_eq!(rows(&editor), [(new.clone(), 1)]);
    editor.open_file(&new).unwrap();
    assert_eq!(rows(&editor), [(new, 1)]);
    editor.set_cursor(CharIdx(2));
    assert_eq!(editor.breakpoint_at_cursor(), Some(&point));
}

/// Saving an open file of a renamed folder would make the old folder again.
#[test]
fn open_files_and_breakpoints_follow_a_renamed_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (dir.path().join("src"), dir.path().join("lib"));
    fs::create_dir(&old).unwrap();
    for file in ["open.rs", "closed.rs"] {
        fs::write(old.join(file), "a\nb\n").unwrap();
    }
    let mut editor = EditorState::new();
    editor.open_file(&old.join("closed.rs")).unwrap();
    let closed = editor.active_buffer_id();
    editor.set_breakpoint(closed, 1, Some(Breakpoint::default()));
    editor.drop_buffer(closed);
    editor.open_file(&old.join("open.rs")).unwrap();
    fs::rename(&old, &new).unwrap();
    editor.rename_open_buffer_path(&old, &new);
    assert_eq!(rows(&editor), [(new.join("closed.rs"), 1)]);
    let path = editor.active_buffer().path().cloned();
    assert_eq!(path, Some(new.join("open.rs")));
    assert_eq!(
        editor.save_active(None, false).unwrap(),
        new.join("open.rs")
    );
    assert!(!old.exists());
}

#[test]
fn a_window_shows_the_breakpoints_of_its_rows() {
    let mut editor = EditorState::new();
    editor.open_text("a\nb\nc\n", Some(PathBuf::from("/nowhere/f.rs")));
    editor.set_cursor(CharIdx(2));
    editor.toggle_breakpoint();
    let shown = |editor: &EditorState| {
        let snapshot = editor.render_snapshot("NORMAL", None, None);
        snapshot.windows[0].breakpoints.clone()
    };
    assert_eq!(
        shown(&editor),
        BTreeMap::from([(BufferRow(1), BreakpointKind::Plain)])
    );
}

#[test]
fn saved_breakpoints_reach_open_files_and_those_opened_later() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().canonicalize().unwrap();
    let (open, later) = (real.join("a.rs"), real.join("b.rs"));
    fs::write(&open, "a\nb\n").unwrap();
    fs::write(&later, "a\nb\n").unwrap();
    let link = real.join("link.rs");
    std::os::unix::fs::symlink(&later, &link).unwrap();
    let mut editor = EditorState::new();
    editor.open_file(&open).unwrap();
    let mut points = Breakpoints::default();
    points.set(1, Breakpoint::default());
    let files = [open.clone(), later].map(|path| (path, points.clone()));
    editor.add_saved_breakpoints(files.into());
    let id = editor.active_buffer_id();
    assert!(editor.buffer(id).unwrap().breakpoints().get(1).is_some());
    editor.open_file(&link).unwrap();
    assert!(editor.active_buffer().breakpoints().get(1).is_some());
    assert_eq!(editor.breakpoints().len(), 2);
}
