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

    // `▎a.rs  x ▎b.rs  x `: the first tab's icon is at column 7.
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
