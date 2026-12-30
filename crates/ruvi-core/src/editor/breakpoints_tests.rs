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

#[test]
fn breakpoints_revision_advances_on_mutations_and_shifts() {
    let dir = tempfile::tempdir().unwrap();
    let (file, renamed) = (dir.path().join("a.rs"), dir.path().join("b.rs"));
    fs::write(&file, "one\ntwo\nthree\nfour\n").unwrap();
    let mut editor = EditorState::new();
    let id = editor.open_file(&file).unwrap();
    let r0 = editor.breakpoints_revision();

    // Setting and removing breakpoints advances revision; no-op removal does not.
    editor.set_breakpoint(id, 2, None);
    assert_eq!(editor.breakpoints_revision(), r0);
    editor.set_breakpoint(id, 2, Some(Breakpoint::default()));
    let r1 = editor.breakpoints_revision();
    assert!(r1 > r0);
    editor.set_breakpoint(id, 2, Some(Breakpoint::default()));
    assert_eq!(editor.breakpoints_revision(), r1);

    // Editing below the breakpoint does not move it or advance revision.
    let end = editor.active_buffer().len_bytes();
    let edits = vec![crate::tx::Edit::new(ByteIdx(end), ByteIdx(end), "five\n")];
    let changes = crate::tx::ChangeSet::from_sorted_edits(edits).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_buffer(id, tx).unwrap();
    assert_eq!(editor.breakpoints_revision(), r1);

    // Inserting a line above the breakpoint shifts it and advances revision.
    let edits = vec![crate::tx::Edit::new(ByteIdx(0), ByteIdx(0), "zero\n")];
    let changes = crate::tx::ChangeSet::from_sorted_edits(edits).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_buffer(id, tx).unwrap();
    let r2 = editor.breakpoints_revision();
    assert!(r2 > r1);

    // Undo shifts it back and advances revision; redo shifts it forward again.
    editor.undo_active().unwrap();
    let r3 = editor.breakpoints_revision();
    assert!(r3 > r2);
    editor.redo_active().unwrap();
    let r4 = editor.breakpoints_revision();
    assert!(r4 > r3);

    // Reloading a shorter file clamps the breakpoint and advances revision.
    fs::write(&file, "only\n").unwrap();
    editor.reload_buffer_from_disk(id).unwrap();
    let r5 = editor.breakpoints_revision();
    assert!(r5 > r4);

    // Closing (keep_breakpoints), renaming, and reopening (restore_breakpoints) advance revision.
    editor.drop_buffer(id);
    let r6 = editor.breakpoints_revision();
    assert!(r6 > r5);
    fs::rename(&file, &renamed).unwrap();
    editor.rename_open_buffer_path(&file, &renamed);
    let r7 = editor.breakpoints_revision();
    assert!(r7 > r6);
    editor.open_file(&renamed).unwrap();
    let r8 = editor.breakpoints_revision();
    assert!(r8 > r7);
}
