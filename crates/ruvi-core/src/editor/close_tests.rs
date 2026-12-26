use super::*;
use crate::coords::ByteIdx;
use crate::tx::{ChangeSet, Edit, TxOrigin};

fn open(editor: &mut EditorState, name: &str) -> BufferId {
    if editor.active_buffer().path().is_some() {
        let _ = editor.new_tab();
    }
    editor.open_text(name, Some(PathBuf::from(format!("/work/{name}"))))
}

fn make_dirty(editor: &mut EditorState, id: BufferId) {
    let changes = ChangeSet::single(
        Edit::new(ByteIdx(0), ByteIdx(0), "x"),
        editor.buffer(id).unwrap().rope(),
    )
    .unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    editor.commit_buffer(id, tx).unwrap();
}

#[test]
fn closing_a_tab_closes_its_file() {
    let mut editor = EditorState::new();
    let a = open(&mut editor, "a");
    let b = open(&mut editor, "b");
    editor.close_tab().unwrap();
    assert_eq!(editor.active_buffer_id(), a);
    assert!(editor.buffer(b).is_none());
}

#[test]
fn unsaved_changes_stop_every_way_of_closing() {
    let mut editor = EditorState::new();
    open(&mut editor, "a");
    let b = open(&mut editor, "b");
    make_dirty(&mut editor, b);
    let refused = LayoutError::UnsavedChanges(b);
    let tab = editor.active_tab_id();
    assert_eq!(editor.close_tab(), Err(refused.clone()));
    assert_eq!(editor.close_active_window(), Err(refused.clone()));
    let first = editor.tab_order()[0];
    editor.switch_tab(first);
    assert_eq!(editor.close_tab_by_id(tab), Err(refused.clone()));
    assert_eq!(editor.active_tab_id(), first, "nothing moves");
    editor.switch_tab(tab);
    editor.split_active(SplitAxis::Vertical, true);
    editor.open_text("c", None);
    assert_eq!(editor.only_active_window(), Err(refused));
    assert_eq!(editor.active_tab_window_count(), 2);
    assert!(editor.buffer(b).unwrap().is_dirty());
}

#[test]
fn a_file_another_window_shows_stays_open() {
    let mut editor = EditorState::new();
    let a = open(&mut editor, "a");
    make_dirty(&mut editor, a);
    editor.split_active(SplitAxis::Vertical, true);
    editor.close_active_window().unwrap();
    assert!(editor.buffer(a).unwrap().is_dirty());
    editor.tab_split_active();
    editor.close_tab().unwrap();
    assert!(editor.buffer(a).unwrap().is_dirty());
    // Both windows of the tab show it: it would close with them.
    let tab = editor.active_tab_id();
    open(&mut editor, "b");
    editor.switch_tab(tab);
    editor.split_active(SplitAxis::Vertical, true);
    assert_eq!(editor.close_tab(), Err(LayoutError::UnsavedChanges(a)));
}

#[test]
fn close_file_closes_its_windows_in_every_tab() {
    let mut editor = EditorState::new();
    let a = open(&mut editor, "a");
    let b = open(&mut editor, "b");
    editor.split_active(SplitAxis::Vertical, true);
    editor.switch_buffer(a);
    make_dirty(&mut editor, a);
    editor.close_file(a);
    assert!(editor.buffer(a).is_none());
    assert_eq!(editor.tab_count(), 1);
    assert_eq!(editor.active_tab_window_count(), 1);
    assert_eq!(editor.active_buffer_id(), b);
}

#[test]
fn closing_the_last_file_leaves_an_empty_buffer() {
    let mut editor = EditorState::new();
    let a = open(&mut editor, "a");
    editor.split_active(SplitAxis::Vertical, true);
    editor.close_file(a);
    assert_eq!(editor.windows.len(), 1);
    assert_eq!(editor.active_buffer().len_bytes(), 0);
    assert_eq!(editor.buffer_ids().count(), 1);
    assert_eq!(
        editor.close_active_window(),
        Err(LayoutError::CannotCloseLastWindow)
    );
}

#[test]
fn scratch_buffers_stay_for_their_owner() {
    let mut editor = EditorState::new();
    open(&mut editor, "a");
    let _ = editor.new_tab();
    let chat = editor.active_buffer_id();
    editor.set_scratch(chat);
    editor.close_tab().unwrap();
    assert!(editor.buffer(chat).is_some());
}
