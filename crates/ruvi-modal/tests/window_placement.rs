#![forbid(unsafe_code)]
//! `[windows]` placement: with the default `open = "tab"` new windows open in
//! their own tab (one window on screen), and lists jump back across tabs.

use ruvi_core::coords::BufferRow;
use ruvi_core::editor::{BufferId, EditorState, QfWindowKind};
use ruvi_core::placement::{WindowOpen, WindowPlacement};
use ruvi_core::quickfix::{DiagSeverity, QuickfixEntry};
use ruvi_modal::{Action, KeySequence, ModalEngine, ScopeContext};

const TEXT: &str = "zero\none\ntwo\nthree\n";

/// An editor with one buffer, the cursor on row 0, and `placement` applied.
fn editor_with(placement: WindowPlacement) -> (EditorState, BufferId) {
    let mut editor = EditorState::new();
    let id = editor.open_text(TEXT, None);
    editor.set_viewport(40, 10);
    editor.set_window_placement(placement);
    (editor, id)
}

fn press(engine: &mut ModalEngine, editor: &mut EditorState, keys: &str) {
    let ctx = ScopeContext::new(editor.active_buffer_id());
    for &kp in KeySequence::parse(keys).expect("keys").as_slice() {
        for action in engine.handle_key(kp, &ctx) {
            let _ = engine.execute_action(action, editor);
        }
    }
}

fn window_count_in_active_tab(editor: &EditorState) -> usize {
    editor.tabs()[&editor.active_tab_id()].len()
}

/// `:vsplit` and `<C-w>s` open a new tab with the same buffer and cursor,
/// and the old tab keeps its single window: the screen shows one window.
#[test]
fn splits_open_in_new_tab_by_default() {
    let (mut editor, buf) = editor_with(WindowPlacement::default());
    let mut engine = ModalEngine::new();
    press(&mut engine, &mut editor, "jj");
    let first_tab = editor.active_tab_id();

    press(&mut engine, &mut editor, ":vsplit<CR>");
    assert_eq!(editor.tab_count(), 2);
    assert_ne!(editor.active_tab_id(), first_tab);
    assert_eq!(window_count_in_active_tab(&editor), 1);
    assert_eq!(editor.tabs()[&first_tab].len(), 1);
    assert_eq!(editor.active_buffer_id(), buf);
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(2));

    press(&mut engine, &mut editor, "<C-w>s");
    assert_eq!(editor.tab_count(), 3);
    assert_eq!(window_count_in_active_tab(&editor), 1);
    // The new tab sits right after the one it was opened from.
    assert_eq!(editor.tab_order()[2], editor.active_tab_id());
}

/// `open = "split"` keeps Vim's behavior: splits stay in the same tab.
#[test]
fn split_mode_keeps_vim_splits() {
    let (mut editor, _) = editor_with(WindowPlacement::uniform(WindowOpen::Split));
    let mut engine = ModalEngine::new();
    press(&mut engine, &mut editor, ":vsplit<CR>");
    assert_eq!(editor.tab_count(), 1);
    assert_eq!(window_count_in_active_tab(&editor), 2);
}

/// `:diffsplit` splits even when everything else opens tabs (default
/// `diff = "split"`): a diff needs both sides visible.
#[test]
fn diff_stays_split_by_default() {
    let other =
        std::env::temp_dir().join(format!("ruvi-diff-placement-{}.txt", std::process::id()));
    std::fs::write(&other, "zero\nONE\n").unwrap();
    let (mut editor, _) = editor_with(WindowPlacement::default());
    let mut engine = ModalEngine::new();
    press(
        &mut engine,
        &mut editor,
        &format!(":diffsplit {}<CR>", other.display()),
    );
    assert_eq!(editor.tab_count(), 1);
    assert_eq!(window_count_in_active_tab(&editor), 2);
    let _ = std::fs::remove_file(&other);
}

fn set_quickfix(editor: &mut EditorState, buf: BufferId) {
    editor.quickfix_mut().set_entries(vec![QuickfixEntry {
        path: std::path::PathBuf::new(),
        buffer_id: Some(buf),
        row: BufferRow(3),
        col: 0,
        text: "three".to_owned(),
        severity: DiagSeverity::Warning,
    }]);
}

/// With lists in tabs, the list opens in its own tab, is reused from any
/// tab, `<CR>` jumps back to the origin window in its tab, and `:cclose`
/// closes the list's tab and returns to the origin window.
#[test]
fn quickfix_in_tab_round_trip() {
    let (mut editor, buf) = editor_with(WindowPlacement::default());
    let mut engine = ModalEngine::new();
    set_quickfix(&mut editor, buf);
    let origin_win = editor.active_window_id();
    let origin_tab = editor.active_tab_id();

    let qf_win = editor.open_quickfix_window(QfWindowKind::Quickfix);
    assert_eq!(editor.tab_count(), 2);
    assert_ne!(editor.active_tab_id(), origin_tab);
    assert_eq!(window_count_in_active_tab(&editor), 1);

    // Reopening from the origin tab reuses the list window in its tab.
    editor.focus_window(origin_win);
    assert_eq!(editor.open_quickfix_window(QfWindowKind::Quickfix), qf_win);
    assert_eq!(editor.tab_count(), 2);

    let _ = engine.execute_action(Action::QuickfixSelectCurrent, &mut editor);
    assert_eq!(editor.active_window_id(), origin_win);
    assert_eq!(editor.active_tab_id(), origin_tab);
    assert_eq!(editor.cursor_row_byte_col().0, BufferRow(3));

    // `:cclose` from the origin tab closes the list's tab.
    assert!(editor.close_quickfix_window(QfWindowKind::Quickfix));
    assert_eq!(editor.tab_count(), 1);
    assert_eq!(editor.active_window_id(), origin_win);
    assert!(editor.window(qf_win).is_none());
}

/// `:cclose` typed inside the list's own tab also returns to the origin.
#[test]
fn quickfix_close_from_its_tab_returns_to_origin() {
    let (mut editor, buf) = editor_with(WindowPlacement::default());
    set_quickfix(&mut editor, buf);
    let origin_win = editor.active_window_id();
    editor.open_quickfix_window(QfWindowKind::Quickfix);
    assert!(editor.close_quickfix_window(QfWindowKind::Quickfix));
    assert_eq!(editor.tab_count(), 1);
    assert_eq!(editor.active_window_id(), origin_win);
}
