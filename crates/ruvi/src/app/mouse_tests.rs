//! Mouse on the tabline: hovering shows a tab's close icon, and a click on
//! the icon closes that tab.

use std::path::PathBuf;

use super::*;

const COLS: u16 = 40;
const ROWS: u16 = 10;

fn mouse(kind: MouseKind, column: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row: 0,
        modifiers: UiKeyModifiers::NONE,
    }
}

#[test]
fn hover_then_click_on_the_icon_closes_that_tab() {
    let mut editor = EditorState::new();
    editor.open_text("a", Some(PathBuf::from("a.rs")));
    let first = editor.active_tab_id();
    let second = editor.new_tab();
    editor.open_text("b", Some(PathBuf::from("b.rs")));
    editor.set_tab_close(ruvi_core::editor::TabClose {
        icon: "x".to_owned(),
        ..ruvi_core::editor::TabClose::default()
    });
    let mut modal = ModalEngine::new();
    let grid = CellGrid::new(COLS, ROWS);
    sync_viewport(&mut editor, COLS, ROWS);

    // `┃a.rs  x ┃b.rs  x `: the first tab's icon is at column 7.
    assert!(handle_mouse_event(
        mouse(MouseKind::Moved, 2),
        &mut editor,
        &mut modal,
        &grid
    ));
    assert!(editor.tab_snapshots()[0].hovered);
    assert!(!handle_mouse_event(
        mouse(MouseKind::Moved, 3),
        &mut editor,
        &mut modal,
        &grid
    ));
    let click = mouse(MouseKind::Down(MouseButton::Left), 7);
    assert!(handle_mouse_event(click, &mut editor, &mut modal, &grid));
    assert_eq!(editor.tab_count(), 1);
    assert_eq!(editor.active_tab_id(), second);
    assert_ne!(first, second);
}

/// The icon of a tab with unsaved changes goes to that tab and asks.
#[test]
fn the_icon_of_an_unsaved_file_asks_first() {
    let mut editor = EditorState::new();
    let id = editor.open_text("a", Some(PathBuf::from("a.rs")));
    let first = editor.active_tab_id();
    let mut modal = ModalEngine::new();
    for &key in ruvi_modal::KeySequence::parse("ix<Esc>")
        .unwrap()
        .as_slice()
    {
        for action in modal.handle_key(key, &build_scope_context(&editor)) {
            modal.execute_action(action, &mut editor).unwrap();
        }
    }
    let _ = editor.new_tab();
    editor.set_tab_close(ruvi_core::editor::TabClose {
        icon: "x".to_owned(),
        ..ruvi_core::editor::TabClose::default()
    });
    let grid = CellGrid::new(COLS, ROWS);
    sync_viewport(&mut editor, COLS, ROWS);
    // `┃+ a.rs  x ┃`: the changes mark moves the icon two columns.
    handle_mouse_event(mouse(MouseKind::Moved, 2), &mut editor, &mut modal, &grid);
    let click = mouse(MouseKind::Down(MouseButton::Left), 9);
    assert!(handle_mouse_event(click, &mut editor, &mut modal, &grid));
    assert_eq!(editor.active_tab_id(), first);
    assert_eq!(editor.tab_count(), 2);
    assert_eq!(modal.save_question().unwrap().closing, Some(id));

    let mut services = RuntimeServices::bare(PluginHost::new());
    app::save_question::ask(&mut editor, &mut modal, &mut services);
    let dialog = editor.dialog().unwrap();
    assert_eq!(dialog.body, ["a.rs has unsaved changes."]);
    assert!(editor.confirm_prompt().is_none(), "asked in one place");
}

#[test]
fn a_double_click_keeps_the_preview_tab() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.rs");
    std::fs::write(&file, "a\n").unwrap();
    let mut editor = EditorState::new();
    let _ = editor.new_tab();
    editor.open_file(&file).unwrap();
    let mut modal = ModalEngine::new();
    let grid = CellGrid::new(COLS, ROWS);
    sync_viewport(&mut editor, COLS, ROWS);
    assert!(editor.tab_snapshots()[1].preview);
    // `┃[No Name]  ` takes the first columns, the file's tab follows.
    let tab_close = editor.tab_close().clone();
    let tabs = editor.tab_snapshots();
    let column = (0..COLS)
        .find(|&col| tabline_hit_test(&tabs, &tab_close, COLS, col, 0) == Some(tabs[1].id))
        .unwrap();
    let click = mouse(MouseKind::Down(MouseButton::Left), column);
    assert!(!handle_mouse_event(click, &mut editor, &mut modal, &grid));
    assert!(handle_mouse_event(click, &mut editor, &mut modal, &grid));
    assert!(!editor.tab_snapshots()[1].preview);
}

#[test]
fn moving_off_tabline_row_clears_hovered_tab() {
    let mut editor = EditorState::new();
    editor.open_text("a", Some(PathBuf::from("a.rs")));
    let _ = editor.new_tab();
    editor.open_text("b", Some(PathBuf::from("b.rs")));
    let mut modal = ModalEngine::new();
    let grid = CellGrid::new(COLS, ROWS);
    sync_viewport(&mut editor, COLS, ROWS);

    assert!(handle_mouse_event(
        mouse(MouseKind::Moved, 2),
        &mut editor,
        &mut modal,
        &grid
    ));
    assert!(editor.tab_snapshots()[0].hovered);

    let row_one = MouseEvent {
        kind: MouseKind::Moved,
        column: 2,
        row: 1,
        modifiers: UiKeyModifiers::NONE,
    };
    assert!(handle_mouse_event(row_one, &mut editor, &mut modal, &grid));
    assert!(!editor.tab_snapshots()[0].hovered);
    assert!(!handle_mouse_event(row_one, &mut editor, &mut modal, &grid));
}
