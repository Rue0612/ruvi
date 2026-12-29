use ruvi_core::editor::diagnostics::FloatMode;
use ruvi_tui::ui::render_snapshot_to_grid;

use super::*;

fn setup_editor_with_float(
    line_count: usize,
    mode: FloatMode,
    term_size: (u16, u16),
) -> (EditorState, ModalEngine, CellGrid) {
    let mut editor = EditorState::new();
    editor.open_text("line1\nline2\nline3\n", None);
    let lines: Vec<String> = (0..line_count).map(|i| format!("float line {i}")).collect();
    editor.open_text_float(lines, mode);

    let mut modal = ModalEngine::new();
    if mode == FloatMode::Insert {
        let ctx = build_scope_context(&editor);
        for action in modal.handle_key(KeyPress::char('i'), &ctx) {
            modal.execute_action(action, &mut editor).unwrap();
        }
    }

    let mut grid = CellGrid::new(term_size.0, term_size.1);
    sync_viewport(&mut editor, term_size.0, term_size.1);
    let theme = crate::theme::builtin_catppuccin_mocha(true);
    let snapshot = editor.render_snapshot(modal.mode().label(), None, None);
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    (editor, modal, grid)
}

#[test]
fn ctrl_d_u_and_page_keys_scroll_overflowing_float_and_keep_cursor_unchanged() {
    let (mut editor, modal, grid) = setup_editor_with_float(20, FloatMode::Normal, (60, 12));
    let cursor_before = editor.cursor();

    // Below cursor row 0 on 60x12: below = 9 -> 8 visible + 1 indicator -> half-page step = 4.
    assert!(handle_key(KeyPress::ctrl('d'), &mut editor, &modal, &grid));
    assert_eq!(
        editor
            .cursor_float_for(FloatMode::Normal)
            .unwrap()
            .scroll_offset,
        4
    );
    assert_eq!(editor.cursor(), cursor_before);

    assert!(handle_key(
        KeyPress::new(ModalKeyCode::PageDown, ModalKeyModifiers::NONE),
        &mut editor,
        &modal,
        &grid,
    ));
    assert_eq!(
        editor
            .cursor_float_for(FloatMode::Normal)
            .unwrap()
            .scroll_offset,
        8
    );

    assert!(handle_key(
        KeyPress::new(ModalKeyCode::PageUp, ModalKeyModifiers::NONE),
        &mut editor,
        &modal,
        &grid,
    ));
    assert_eq!(
        editor
            .cursor_float_for(FloatMode::Normal)
            .unwrap()
            .scroll_offset,
        4
    );

    assert!(handle_key(KeyPress::ctrl('u'), &mut editor, &modal, &grid));
    assert_eq!(
        editor
            .cursor_float_for(FloatMode::Normal)
            .unwrap()
            .scroll_offset,
        0
    );

    // Pruning in Normal mode keeps the float open because cursor/version/mode are unchanged.
    editor.prune_cursor_float(Some(FloatMode::Normal));
    assert!(editor.cursor_float_for(FloatMode::Normal).is_some());
}

#[test]
fn non_overflowing_float_passes_scroll_keys_through_to_editor() {
    let (mut editor, modal, grid) = setup_editor_with_float(3, FloatMode::Normal, (60, 16));
    assert!(!handle_key(KeyPress::ctrl('d'), &mut editor, &modal, &grid));
    assert!(!handle_key(KeyPress::ctrl('u'), &mut editor, &modal, &grid));
    assert!(!handle_key(
        KeyPress::new(ModalKeyCode::PageDown, ModalKeyModifiers::NONE),
        &mut editor,
        &modal,
        &grid,
    ));
    assert!(!handle_key(
        KeyPress::new(ModalKeyCode::PageUp, ModalKeyModifiers::NONE),
        &mut editor,
        &modal,
        &grid,
    ));
}

#[test]
fn esc_dismisses_cursor_float_in_normal_mode_only() {
    let esc = KeyPress::new(ModalKeyCode::Esc, ModalKeyModifiers::NONE);
    let (mut editor, modal, grid) = setup_editor_with_float(3, FloatMode::Normal, (60, 16));
    assert!(handle_key(esc, &mut editor, &modal, &grid));
    assert!(editor.cursor_float_for(FloatMode::Normal).is_none());
    // Pressing Esc again with no float open passes through.
    assert!(!handle_key(esc, &mut editor, &modal, &grid));

    // In Insert mode, Esc is NOT intercepted so Insert mode exits normally.
    let (mut editor, modal, grid) = setup_editor_with_float(20, FloatMode::Insert, (60, 12));
    assert!(!handle_key(esc, &mut editor, &modal, &grid));
}

#[test]
fn insert_mode_signature_help_scrolls_on_ctrl_d_without_blocking_typing() {
    let (mut editor, modal, grid) = setup_editor_with_float(20, FloatMode::Insert, (60, 12));
    // Plain characters pass straight through to Insert mode.
    assert!(!handle_key(KeyPress::char('d'), &mut editor, &modal, &grid));
    assert!(!handle_key(KeyPress::char('u'), &mut editor, &modal, &grid));
    assert!(!handle_key(KeyPress::char('a'), &mut editor, &modal, &grid));
    // Ctrl-d scrolls the overflowing signature help float.
    assert!(handle_key(KeyPress::ctrl('d'), &mut editor, &modal, &grid));
    assert!(
        editor
            .cursor_float_for(FloatMode::Insert)
            .unwrap()
            .scroll_offset
            > 0
    );
}

#[test]
fn mouse_wheel_over_overflowing_float_scrolls_float_instead_of_window() {
    let (mut editor, mut modal, grid) = setup_editor_with_float(20, FloatMode::Normal, (60, 12));
    let anchor = grid.cursor_pos().unwrap();
    let float = editor.cursor_float_for(FloatMode::Normal).unwrap();
    let layout = cursor_float_layout(float, anchor, (grid.width(), grid.height())).unwrap();
    let top_row_before = editor.active_window().top_visual_row;

    let over_float = MouseEvent {
        kind: MouseKind::ScrollDown,
        column: layout.col + 1,
        row: layout.top + 1,
        modifiers: UiKeyModifiers::NONE,
    };
    assert!(handle_mouse_event(
        over_float,
        &mut editor,
        &mut modal,
        &grid
    ));
    assert_eq!(
        editor
            .cursor_float_for(FloatMode::Normal)
            .unwrap()
            .scroll_offset,
        MOUSE_SCROLL_LINES
    );
    assert_eq!(editor.active_window().top_visual_row, top_row_before);

    // Wheel outside the float does not scroll the float.
    let outside = MouseEvent {
        kind: MouseKind::ScrollDown,
        column: grid.width() - 1,
        row: 0,
        modifiers: UiKeyModifiers::NONE,
    };
    let offset_before = editor
        .cursor_float_for(FloatMode::Normal)
        .unwrap()
        .scroll_offset;
    let _ = handle_mouse_event(outside, &mut editor, &mut modal, &grid);
    assert_eq!(
        editor
            .cursor_float_for(FloatMode::Normal)
            .unwrap()
            .scroll_offset,
        offset_before
    );
}
