use std::fs;

use tempfile::{TempDir, tempdir};

use super::*;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, TxOrigin};

fn files(names: &[&str]) -> (TempDir, Vec<PathBuf>) {
    let dir = tempdir().unwrap();
    let paths = names
        .iter()
        .map(|name| {
            let path = dir.path().join(name);
            fs::write(&path, format!("{name}\nsecond\n")).unwrap();
            path
        })
        .collect();
    (dir, paths)
}

fn edit(editor: &mut EditorState, id: BufferId) {
    let changes = ChangeSet::single(
        Edit::new(ByteIdx(0), ByteIdx(0), "x"),
        editor.buffer(id).unwrap().rope(),
    )
    .unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_buffer(id, tx).unwrap();
}

/// Opens `path` in a tab that stays: these tests are not about the preview.
fn open_kept(editor: &mut EditorState, path: &Path) -> Result<BufferId, IoError> {
    let id = editor.open_file(path)?;
    editor.pin(id);
    Ok(id)
}

/// The buffers on the tabline, one per tab.
fn tabs(editor: &EditorState) -> Vec<BufferId> {
    let shown = |tab: &TabId| editor.windows[&editor.tab_pages[tab].active_window].buffer_id;
    editor.tab_order.iter().map(shown).collect()
}

#[test]
fn each_file_gets_a_tab_and_an_open_one_goes_to_its_own() {
    let (_dir, paths) = files(&["a", "b"]);
    let mut editor = EditorState::new();
    let a = open_kept(&mut editor, &paths[0]).unwrap();
    let b = open_kept(&mut editor, &paths[1]).unwrap();
    // The first took the place of the empty buffer.
    assert_eq!(tabs(&editor), [a, b]);
    editor.set_cursor(CharIdx(1));
    assert_eq!(open_kept(&mut editor, &paths[0]).unwrap(), a);
    assert_eq!(editor.active_buffer_id(), a);
    assert_eq!(open_kept(&mut editor, &paths[1]).unwrap(), b);
    assert_eq!(tabs(&editor), [a, b]);
    assert_eq!(editor.cursor(), CharIdx(1), "the tab keeps its place");
}

#[test]
fn a_file_opened_under_other_names_is_the_same_tab() {
    let (dir, paths) = files(&["a", "b"]);
    let mut editor = EditorState::new();
    let a = open_kept(&mut editor, &paths[0]).unwrap();
    open_kept(&mut editor, &paths[1]).unwrap();
    let dotted = dir.path().join(".").join("a");
    assert_eq!(open_kept(&mut editor, &dotted).unwrap(), a);
    #[cfg(unix)]
    {
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&paths[0], &link).unwrap();
        assert_eq!(open_kept(&mut editor, &link).unwrap(), a);
    }
    // Another program replaced the file: same name, another inode.
    let new = dir.path().join("new");
    fs::write(&new, "new\n").unwrap();
    fs::rename(&new, &paths[0]).unwrap();
    assert_eq!(open_kept(&mut editor, &paths[0]).unwrap(), a);
    // Not on disk yet.
    let absent = dir.path().join("absent");
    let id = open_kept(&mut editor, &absent).unwrap();
    editor.go_to_buffer(a);
    assert_eq!(open_kept(&mut editor, &absent).unwrap(), id);
    assert_eq!(editor.tab_count(), 3);
}

#[test]
fn a_file_that_cannot_be_read_opens_nothing() {
    let (dir, paths) = files(&["a"]);
    let mut editor = EditorState::new();
    let a = open_kept(&mut editor, &paths[0]).unwrap();
    assert!(open_kept(&mut editor, dir.path()).is_err());
    let split = editor.open_file_in_window(dir.path(), WindowKind::Diff, SplitAxis::Vertical, true);
    assert!(split.is_err());
    assert_eq!(tabs(&editor), [a]);
    assert_eq!(editor.windows.len(), 1);
}

#[test]
fn an_open_file_in_a_split_is_focused_there() {
    let (_dir, paths) = files(&["a", "b"]);
    let mut editor = EditorState::new();
    editor.set_window_placement(crate::placement::WindowPlacement::uniform(
        WindowOpen::Split,
    ));
    let a = open_kept(&mut editor, &paths[0]).unwrap();
    let left = editor.active_window_id();
    editor
        .open_file_in_window(&paths[1], WindowKind::Split, SplitAxis::Vertical, true)
        .unwrap();
    assert_eq!(editor.tab_count(), 1);
    assert_eq!(open_kept(&mut editor, &paths[0]).unwrap(), a);
    assert_eq!(editor.active_window_id(), left);
}

#[test]
fn jumps_go_back_and_forward_across_tabs() {
    let (_dir, paths) = files(&["a", "b"]);
    let mut editor = EditorState::new();
    let a = open_kept(&mut editor, &paths[0]).unwrap();
    editor.set_cursor(CharIdx(3));
    editor.record_jump();
    let b = open_kept(&mut editor, &paths[1]).unwrap();
    assert!(editor.jump_back().unwrap());
    assert_eq!(
        (editor.active_buffer_id(), editor.cursor()),
        (a, CharIdx(3))
    );
    assert!(editor.jump_forward().unwrap());
    assert_eq!(editor.active_buffer_id(), b);
    // A closed file opens again; a closed page without a file is skipped.
    editor.close_tab_by_id(editor.tab_order[0]).unwrap();
    editor.record_jump();
    let _ = editor.new_tab();
    editor.record_jump();
    editor.close_tab().unwrap();
    assert!(editor.jump_back().unwrap());
    assert!(editor.active_buffer().path().is_some());
}

#[test]
fn files_changed_in_the_background_get_a_tab_at_the_end() {
    let (_dir, paths) = files(&["a", "b", "c", "d"]);
    let mut editor = EditorState::new();
    let a = open_kept(&mut editor, &paths[0]).unwrap();
    let b = open_kept(&mut editor, &paths[1]).unwrap();
    editor.go_to_buffer(a);
    let changed = editor.open_file_hidden(&paths[2]).unwrap();
    let read = editor.open_file_hidden(&paths[3]).unwrap();
    assert!(!editor.show_hidden_changes());
    assert!(!editor.listed_buffer_ids().any(|id| id == changed));
    edit(&mut editor, changed);
    let recent = editor.recent_windows().to_vec();
    assert!(editor.show_hidden_changes());
    assert!(!editor.show_hidden_changes());
    assert_eq!(tabs(&editor), [a, b, changed]);
    assert_eq!(editor.active_buffer_id(), a);
    assert_eq!(editor.recent_windows(), recent);
    assert!(editor.is_untouched(read));
}

#[test]
fn a_location_list_goes_on_in_the_file_it_led_to() {
    let (_dir, paths) = files(&["a", "b"]);
    let mut editor = EditorState::new();
    open_kept(&mut editor, &paths[0]).unwrap();
    let owner = editor.active_window_id();
    let entry = QuickfixEntry {
        path: paths[1].clone(),
        buffer_id: None,
        row: BufferRow(1),
        col: 0,
        text: String::new(),
        severity: crate::quickfix::DiagSeverity::Info,
        code: None,
    };
    editor.active_loclist_mut().set_entries(vec![entry.clone()]);
    editor.jump_to_loclist_entry(owner, &entry).unwrap();
    assert_ne!(editor.active_window_id(), owner);
    assert_eq!(editor.loclist_window(), owner);
    editor.close_tab_by_id(editor.tab_order[0]).unwrap();
    assert_eq!(editor.loclist_window(), editor.active_window_id());
}
