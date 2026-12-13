use super::*;

/// Records the lifecycle events it receives.
struct EventLog(std::rc::Rc<std::cell::RefCell<Vec<crate::plugin::EventKind>>>);

impl crate::plugin::Plugin for EventLog {
    fn name(&self) -> &'static str {
        "event_log"
    }
    fn on_event(&mut self, event: &PluginEvent, _cx: &mut crate::plugin::PluginContext<'_>) {
        self.0.borrow_mut().push(event.kind());
    }
}

#[test]
fn insert_and_yank_events_reach_subscribed_plugins() {
    use crate::plugin::{LoadOn, PluginSpec};

    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut plugins = PluginHost::new();
    let sink = std::rc::Rc::clone(&log);
    plugins.register(PluginSpec {
        name: "event_log",
        load_on: LoadOn::Lazy,
        events: &[
            EventKind::InsertEnter,
            EventKind::InsertLeave,
            EventKind::TextYankPost,
        ],
        command_prefix: None,
        factory: Box::new(move || Box::new(EventLog(sink))),
    });
    let mut services = RuntimeServices {
        xdg_paths: None,
        persistence: None,
        persistent_state: PersistentState::default(),
        watcher: None,
        plugins,
        externals: None,
        plugin_events: Vec::new(),
        key_hints: None,
        theme: UiTheme::default(),
        known_buffers: BTreeMap::new(),
        ec_applied: BTreeSet::new(),
        lsp: None,
        tree_float: None,
    };
    let mut editor = EditorState::new();
    editor.open_text("hello\n", None);
    let mut modal = ModalEngine::new();
    let mut grid = CellGrid::new(40, 10);
    let config = RuviConfig::default();
    let mut last_mode = modal.mode();

    let press = |keys: &str, editor: &mut EditorState, modal: &mut ModalEngine| {
        for kp in ruvi_modal::KeySequence::parse(keys).unwrap().as_slice() {
            let ctx = build_scope_context(editor);
            for act in modal.handle_key(*kp, &ctx) {
                let _ = modal.execute_action(act, editor);
            }
        }
    };
    for keys in ["yy", "i", "<Esc>"] {
        press(keys, &mut editor, &mut modal);
        note_mode_change(&mut last_mode, &modal, &mut services);
        let had = flush_plugin_events(&mut editor, &mut modal, &config, &mut grid, &mut services);
        assert!(had, "{keys} caused an event");
    }
    let had = flush_plugin_events(&mut editor, &mut modal, &config, &mut grid, &mut services);
    assert!(!had);

    assert_eq!(
        *log.borrow(),
        [
            EventKind::TextYankPost,
            EventKind::InsertEnter,
            EventKind::InsertLeave
        ]
    );
}

#[test]
fn coalesces_consecutive_resizes_while_preserving_input_order() {
    let raw = vec![
        AppEvent::Resize { cols: 80, rows: 24 },
        AppEvent::Resize {
            cols: 100,
            rows: 30,
        },
        AppEvent::Input(InputEvent::Key(UiKeyEvent::new(
            UiKeyCode::Char('j'),
            UiKeyModifiers::NONE,
        ))),
        AppEvent::Resize {
            cols: 120,
            rows: 40,
        },
        AppEvent::Resize {
            cols: 132,
            rows: 45,
        },
    ];

    let mut out = Vec::new();
    coalesce_events(&raw, &mut out);

    assert_eq!(out.len(), 3);
    assert_eq!(
        out[0],
        AppEvent::Resize {
            cols: 100,
            rows: 30
        }
    );
    assert!(matches!(out[1], AppEvent::Input(InputEvent::Key(_))));
    assert_eq!(
        out[2],
        AppEvent::Resize {
            cols: 132,
            rows: 45
        }
    );
}

#[test]
fn maps_ui_keys_and_ignores_releases() {
    let press = UiKeyEvent::new(UiKeyCode::Char('z'), UiKeyModifiers::CONTROL);
    assert_eq!(map_ui_key_event(press), Some(KeyPress::ctrl('z')));

    let release = UiKeyEvent {
        code: UiKeyCode::Char('z'),
        modifiers: UiKeyModifiers::CONTROL,
        kind: KeyEventKind::Release,
    };
    assert_eq!(map_ui_key_event(release), None);
}

#[test]
fn maps_ctrl_shift_alternate_key_without_collapsing_shift() {
    // Kitty REPORT_ALTERNATE_KEYS `CSI 97:65;6u` arrives from crossterm as Char('A') + CONTROL.
    let csi_alt = UiKeyEvent::new(UiKeyCode::Char('A'), UiKeyModifiers::CONTROL);
    let csi_plain = UiKeyEvent::new(
        UiKeyCode::Char('a'),
        UiKeyModifiers::CONTROL | UiKeyModifiers::SHIFT,
    );
    let expected = KeyPress::new(
        ModalKeyCode::Char('a'),
        ModalKeyModifiers::new(true, true, false),
    );
    assert_eq!(map_ui_key_event(csi_alt), Some(expected));
    assert_eq!(map_ui_key_event(csi_plain), Some(expected));
    assert_ne!(
        map_ui_key_event(csi_alt),
        map_ui_key_event(UiKeyEvent::new(
            UiKeyCode::Char('a'),
            UiKeyModifiers::CONTROL
        ))
    );

    // Alt must be preserved alongside promoted Ctrl+Shift.
    let ctrl_alt_shift = UiKeyEvent::new(
        UiKeyCode::Char('A'),
        UiKeyModifiers::CONTROL | UiKeyModifiers::ALT,
    );
    assert_eq!(
        map_ui_key_event(ctrl_alt_shift),
        Some(KeyPress::new(
            ModalKeyCode::Char('a'),
            ModalKeyModifiers::new(true, true, true),
        ))
    );
}

#[test]
fn rejects_super_and_hyper_modified_keys() {
    let cases = [
        UiKeyEvent::new(UiKeyCode::Char('x'), UiKeyModifiers::SUPER),
        UiKeyEvent::new(UiKeyCode::Char('q'), UiKeyModifiers::HYPER),
        UiKeyEvent::new(
            UiKeyCode::Char('c'),
            UiKeyModifiers::SUPER | UiKeyModifiers::CONTROL,
        ),
        UiKeyEvent::new(UiKeyCode::Enter, UiKeyModifiers::HYPER),
        UiKeyEvent::new(UiKeyCode::Null, UiKeyModifiers::SUPER),
    ];
    for ev in cases {
        assert_eq!(map_ui_key_event(ev), None, "expected None for {ev:?}");
    }
}

#[test]
fn maps_shifted_chars_into_insert_char_actions() {
    let mut editor = EditorState::new();
    editor.open_text("", None);
    let mut modal = ModalEngine::new();
    let ctx = build_scope_context(&editor);

    // Enter Insert mode first.
    let enter_insert =
        map_ui_key_event(UiKeyEvent::new(UiKeyCode::Char('i'), UiKeyModifiers::NONE)).unwrap();
    for act in modal.handle_key(enter_insert, &ctx) {
        modal.execute_action(act, &mut editor).unwrap();
    }
    assert_eq!(modal.mode(), Mode::Insert);

    let inputs = [
        // Kitty REPORT_ALTERNATE_KEYS (shifted glyph resolved, SHIFT cleared)
        (
            UiKeyEvent::new(UiKeyCode::Char('A'), UiKeyModifiers::NONE),
            'A',
        ),
        (
            UiKeyEvent::new(UiKeyCode::Char(':'), UiKeyModifiers::NONE),
            ':',
        ),
        (
            UiKeyEvent::new(UiKeyCode::Char('"'), UiKeyModifiers::NONE),
            '"',
        ),
        (
            UiKeyEvent::new(UiKeyCode::Char('É'), UiKeyModifiers::NONE),
            'É',
        ),
        // Legacy terminal uppercase / shifted symbol with SHIFT flag intact
        (
            UiKeyEvent::new(UiKeyCode::Char('Z'), UiKeyModifiers::SHIFT),
            'Z',
        ),
        (
            UiKeyEvent::new(UiKeyCode::Char('?'), UiKeyModifiers::SHIFT),
            '?',
        ),
    ];

    for (ui_ev, expected_ch) in inputs {
        let kp = map_ui_key_event(ui_ev).expect("key should map");
        let actions = modal.handle_key(kp, &ctx);
        assert_eq!(actions, vec![Action::InsertChar(expected_ch)]);
    }
}

#[test]
fn applies_initial_line_and_column_clamped() {
    let mut editor = EditorState::new();
    editor.open_text("first\nsecond line\nthird\n", None);
    apply_initial_cursor(&mut editor, Some(2), Some(8));
    // Row 1 ("second line"), col 7 ('l') -> char index 6 + 7 = 13
    assert_eq!(editor.cursor(), CharIdx(13));
}

#[test]
fn mouse_click_maps_wrapped_continuation_tabs_and_eol_clamping() {
    // Wrapped continuation after line 0 (20x10 -> gutter=6, text_cols=14)
    let mut editor = EditorState::new();
    editor.open_text("first\n0123456789abcdefghij\n", None);
    sync_viewport(&mut editor, 20, 10);
    // 0-based (col=6, row=2) -> 'e' on line 1 offset 14 -> char idx 6 + 14 = 20
    assert_eq!(
        mouse_click_to_char_idx(6, 2, 20, 10, &editor, Mode::Normal),
        Some(CharIdx(20))
    );
    // Past EOL on line 0 ("first", len 5) clamps to last char 't' (idx 4) in Normal,
    // and to EOL (idx 5) in Insert mode.
    assert_eq!(
        mouse_click_to_char_idx(18, 0, 20, 10, &editor, Mode::Normal),
        Some(CharIdx(4))
    );
    assert_eq!(
        mouse_click_to_char_idx(18, 0, 20, 10, &editor, Mode::Insert),
        Some(CharIdx(5))
    );

    // Tab display-column mapping (40x10 -> gutter=6, tabstop=8 -> 'h' at screen col 14)
    let mut tab_editor = EditorState::new();
    tab_editor.open_text("\thello_world\n", None);
    sync_viewport(&mut tab_editor, 40, 10);
    assert_eq!(
        mouse_click_to_char_idx(14, 0, 40, 10, &tab_editor, Mode::Normal),
        Some(CharIdx(1))
    );
}

#[derive(Default)]
struct MockFrontend {
    cols: u16,
    rows: u16,
    renders: usize,
}

impl Frontend for MockFrontend {
    fn size(&self) -> Result<(u16, u16), UiError> {
        Ok((self.cols, self.rows))
    }

    fn poll_event(&mut self, _timeout: Duration) -> Result<Option<InputEvent>, UiError> {
        Ok(None)
    }

    fn render(&mut self, _grid: &CellGrid) -> Result<(), UiError> {
        self.renders += 1;
        Ok(())
    }

    fn invalidate_all(&mut self) {}

    fn suspend_prepare(&mut self) -> Result<(), UiError> {
        Ok(())
    }

    fn resume_rearm(&mut self) -> Result<(), UiError> {
        Ok(())
    }
}

#[test]
fn sync_viewport_updates_all_visible_split_panes() {
    let mut editor = EditorState::new();
    editor.open_text("left pane line\n", None);
    let left_id = editor.active_window_id();
    let right_id = editor.split_active(ruvi_core::layout::SplitAxis::Vertical, true);
    let bottom_id = editor.split_active(ruvi_core::layout::SplitAxis::Horizontal, true);

    sync_viewport(&mut editor, 80, 24);
    assert_eq!(
        editor.last_layout_area(),
        Rect {
            row: 0,
            col: 0,
            width: 80,
            height: 23,
        }
    );

    let left_vp = editor.window(left_id).unwrap().viewport();
    let right_vp = editor.window(right_id).unwrap().viewport();
    let bottom_vp = editor.window(bottom_id).unwrap().viewport();
    assert!(left_vp.0 < 40 && right_vp.0 < 40);
    assert_eq!(left_vp.1, 22);
    assert_eq!(right_vp.1, 10);
    assert_eq!(bottom_vp.1, 10);
}

#[test]
fn render_frame_projects_visual_selection_highlight_and_clears_on_exit() {
    let mut editor = EditorState::new();
    editor.open_text("hello world\n", None);
    let mut modal = ModalEngine::new();
    let ctx = build_scope_context(&editor);
    let theme = builtin_catppuccin_mocha(true);
    let mut grid = CellGrid::new(40, 10);
    let mut frontend = MockFrontend {
        cols: 40,
        rows: 10,
        renders: 0,
    };

    // Enter Visual Char mode and select "hel".
    for kp in [
        KeyPress::char('v'),
        KeyPress::char('l'),
        KeyPress::char('l'),
    ] {
        for act in modal.handle_key(kp, &ctx) {
            modal.execute_action(act, &mut editor).unwrap();
        }
    }
    render_frame(&mut editor, &modal, &theme, &mut grid, &mut frontend).unwrap();
    assert_eq!(frontend.renders, 1);
    assert!(editor.visual_selection().is_some());
    // Gutter is 6 columns (`2 sign + 4 number`), so row 0 cols 6..9 hold "hel".
    assert_eq!(grid.get(0, 6).unwrap().bg, theme.visual_bg);
    assert_eq!(grid.get(0, 8).unwrap().bg, theme.visual_bg);
    assert_ne!(grid.get(0, 9).unwrap().bg, theme.visual_bg);

    // Exit Visual mode -> snapshot visual_selection clears on next render.
    for act in modal.handle_key(
        KeyPress::new(ModalKeyCode::Esc, ModalKeyModifiers::NONE),
        &ctx,
    ) {
        modal.execute_action(act, &mut editor).unwrap();
    }
    render_frame(&mut editor, &modal, &theme, &mut grid, &mut frontend).unwrap();
    assert!(editor.visual_selection().is_none());
    assert_ne!(grid.get(0, 6).unwrap().bg, theme.visual_bg);
}

/// Mouse step for the drag-select tests: `(kind, col, row)`.
type MouseStep = (MouseKind, u16, u16);

/// Runs `keys` then `steps` against "hello world\nsecond line here\nthird\n" in a
/// 40x10 grid and returns `(mode, visual anchor, cursor)`.
///
/// Expected values in the callers were checked against Neovim 0.9.5 with `mouse=a`
/// (`nvim_input_mouse` on an attached 40x10 UI); ruvi columns are shifted by the
/// 6-column gutter.
fn run_mouse_steps(keys: &str, steps: &[MouseStep]) -> (Mode, Option<usize>, usize) {
    let mut editor = EditorState::new();
    editor.open_text("hello world\nsecond line here\nthird\n", None);
    let mut modal = ModalEngine::new();
    let grid = CellGrid::new(40, 10);
    sync_viewport(&mut editor, 40, 10);
    for ch in keys.chars() {
        let ctx = build_scope_context(&editor);
        for act in modal.handle_key(KeyPress::char(ch), &ctx) {
            modal.execute_action(act, &mut editor).unwrap();
        }
    }
    for &(kind, column, row) in steps {
        handle_mouse_event(
            MouseEvent {
                kind,
                column,
                row,
                modifiers: UiKeyModifiers::NONE,
            },
            &mut editor,
            &mut modal,
            &grid,
        );
    }
    let anchor = modal.visual_selection_snapshot(&editor).map(|v| v.anchor.0);
    (modal.mode(), anchor, editor.cursor().0)
}

const PRESS: MouseKind = MouseKind::Down(MouseButton::Left);
const DRAG: MouseKind = MouseKind::Drag(MouseButton::Left);
const RELEASE: MouseKind = MouseKind::Up(MouseButton::Left);

#[test]
fn mouse_drag_starts_charwise_visual_like_nvim() {
    let visual = Mode::Visual(ruvi_modal::VisualKind::Char);
    // nvim: press (0,2) drag (1,4) -> v, anchor 1:3, cursor 2:5.
    assert_eq!(
        run_mouse_steps("", &[(PRESS, 8, 0), (DRAG, 10, 1), (RELEASE, 10, 1)]),
        (visual, Some(2), 16)
    );
    // nvim: press (1,6) drag (0,1) -> backwards selection, anchor 2:7, cursor 1:2.
    assert_eq!(
        run_mouse_steps("", &[(PRESS, 12, 1), (DRAG, 7, 0)]),
        (visual, Some(18), 1)
    );
    // nvim: dragging past the end of "third" lands on its line break (3:6).
    assert_eq!(
        run_mouse_steps("", &[(PRESS, 7, 2), (DRAG, 26, 2)]),
        (visual, Some(30), 34)
    );
    // nvim: from Insert mode a drag also selects, anchored at the press.
    assert_eq!(
        run_mouse_steps("i", &[(PRESS, 8, 0), (DRAG, 10, 1)]),
        (visual, Some(2), 16)
    );
    // nvim: a drag that stays in the pressed cell does not start Visual mode.
    assert_eq!(
        run_mouse_steps("", &[(PRESS, 8, 0), (DRAG, 8, 0), (RELEASE, 8, 0)]),
        (Mode::Normal, None, 2)
    );
}

#[test]
fn clicking_the_fold_marker_toggles_the_fold() {
    let mut editor = EditorState::new();
    let mut opts = editor.active_window().options.clone();
    opts.foldcolumn = true;
    editor.set_window_options(opts);
    editor.open_text("a\n  b {\n    c\n  }\nd\n", None);
    editor.close_fold_range(1, 3);
    let mut modal = ModalEngine::new();
    let grid = CellGrid::new(40, 10);
    sync_viewport(&mut editor, 40, 10);
    let click = |editor: &mut EditorState, modal: &mut ModalEngine, column, row| {
        handle_mouse_event(
            MouseEvent {
                kind: PRESS,
                column,
                row,
                modifiers: UiKeyModifiers::NONE,
            },
            editor,
            modal,
            &grid,
        )
    };
    // The fold line is screen row 1; its marker follows the sign column
    // (2) and the line numbers (4): column 6.
    assert!(!editor.closed_folds().is_empty());
    assert!(click(&mut editor, &mut modal, 6, 1));
    assert!(editor.closed_folds().is_empty());
    assert_eq!(
        editor.cursor().0,
        0,
        "a marker click does not move the cursor"
    );
    // Without a grammar the opened fold can't be closed again by click,
    // so a click on a row without a fold start just places the cursor.
    click(&mut editor, &mut modal, 0, 2);
    assert_eq!(editor.cursor_row_byte_col().0.0, 2);
}

#[test]
fn mouse_click_in_same_window_ends_visual_like_nvim() {
    // nvim: after a drag selection, a plain click returns to Normal at 3:2.
    assert_eq!(
        run_mouse_steps(
            "",
            &[
                (PRESS, 8, 0),
                (DRAG, 10, 1),
                (RELEASE, 10, 1),
                (PRESS, 7, 2),
                (RELEASE, 7, 2)
            ]
        ),
        (Mode::Normal, None, 30)
    );
    // nvim: `vj` then click (0,4) -> Normal at 1:5.
    assert_eq!(
        run_mouse_steps("vj", &[(PRESS, 10, 0), (RELEASE, 10, 0)]),
        (Mode::Normal, None, 4)
    );
}

#[test]
fn mouse_click_switches_splits_exits_visual_and_maps_coordinates() {
    let mut editor = EditorState::new();
    editor.open_text("left_alpha\nleft_beta\n", None);
    let left_win = editor.active_window_id();
    let right_win = editor.split_active(ruvi_core::layout::SplitAxis::Vertical, true);
    editor.open_text("right_one\nright_two\n", None);

    let mut modal = ModalEngine::new();
    let grid = CellGrid::new(40, 10);
    sync_viewport(&mut editor, 40, 10);

    // Start Visual mode in right split (`right_win`).
    let ctx = build_scope_context(&editor);
    for act in modal.handle_key(KeyPress::char('v'), &ctx) {
        modal.execute_action(act, &mut editor).unwrap();
    }
    assert!(modal.mode().is_visual());

    // Left pane is col 0..19 (gutter 6 -> text starts at col 6).
    // Click row 1, col 8 in left pane -> focuses left_win, exits Visual mode, lands on "left_beta"[2] = 'f'.
    let changed = handle_mouse_event(
        MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            column: 8,
            row: 1,
            modifiers: UiKeyModifiers::NONE,
        },
        &mut editor,
        &mut modal,
        &grid,
    );
    assert!(changed);
    assert_eq!(editor.active_window_id(), left_win);
    assert_eq!(modal.mode(), Mode::Normal);
    // "left_alpha\n" = 11 chars + 2 = CharIdx(13)
    assert_eq!(editor.cursor(), CharIdx(13));
    assert_ne!(left_win, right_win);
}

#[test]
fn mouse_click_switches_tabs_and_exits_visual_mode() {
    let mut editor = EditorState::new();
    editor.open_text("tab1_text\n", None);
    let tab1 = editor.active_tab_id();
    let tab2 = editor.new_tab();
    editor.open_text("tab2_text\n", None);
    assert_eq!(editor.active_tab_id(), tab2);

    let mut modal = ModalEngine::new();
    let grid = CellGrid::new(40, 10);
    sync_viewport(&mut editor, 40, 10);

    let ctx = build_scope_context(&editor);
    for act in modal.handle_key(KeyPress::char('v'), &ctx) {
        modal.execute_action(act, &mut editor).unwrap();
    }
    assert!(modal.mode().is_visual());

    // Click on Tab 1 label at row 0, col 1.
    let switched = handle_mouse_event(
        MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            column: 1,
            row: 0,
            modifiers: UiKeyModifiers::NONE,
        },
        &mut editor,
        &mut modal,
        &grid,
    );
    assert!(switched);
    assert_eq!(editor.active_tab_id(), tab1);
    assert_eq!(modal.mode(), Mode::Normal);
}

#[test]
fn mouse_click_respects_diff_filler_rows() {
    let mut editor = EditorState::new();
    editor.open_text("same\nbottom\n", None);
    let left_win = editor.active_window_id();
    let right_win = editor.split_active(ruvi_core::layout::SplitAxis::Vertical, true);
    editor.open_text("same\ninserted1\ninserted2\nbottom\n", None);
    editor.enable_diff_pair(left_win, right_win);

    let mut modal = ModalEngine::new();
    let grid = CellGrid::new(40, 10);
    sync_viewport(&mut editor, 40, 10);

    // Left pane renders:
    // row 0: "same" (buffer row 0)
    // row 1: filler "---"
    // row 2: filler "---"
    // row 3: "bottom" (buffer row 1)
    // Clicking filler row 1 focuses left_win without moving cursor to "bottom".
    editor.focus_window(left_win);
    editor.set_cursor(CharIdx(0));
    let filler_click = handle_mouse_event(
        MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            column: 7,
            row: 1,
            modifiers: UiKeyModifiers::NONE,
        },
        &mut editor,
        &mut modal,
        &grid,
    );
    assert!(!filler_click);
    assert_eq!(editor.cursor(), CharIdx(0));

    // Clicking row 3 col 7 lands on "bottom"[1] = 'o' (char idx 5 + 1 = 6).
    let bottom_click = handle_mouse_event(
        MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            column: 7,
            row: 3,
            modifiers: UiKeyModifiers::NONE,
        },
        &mut editor,
        &mut modal,
        &grid,
    );
    assert!(bottom_click);
    assert_eq!(editor.cursor(), CharIdx(6));
}

#[test]
fn mouse_wheel_scrolls_hovered_window_and_syncs_scrollbind() {
    let mut editor = EditorState::new();
    let lines: String = (0..30).map(|i| format!("line {i}\n")).collect();
    editor.open_text(&lines, None);
    let left_win = editor.active_window_id();
    let right_win = editor.split_active(ruvi_core::layout::SplitAxis::Vertical, true);
    editor.open_text(&lines, None);
    editor.set_window_scrollbind(left_win, true);
    editor.set_window_scrollbind(right_win, true);

    let mut modal = ModalEngine::new();
    let grid = CellGrid::new(40, 10);
    sync_viewport(&mut editor, 40, 10);

    // Active window is right_win, but mouse wheel is over left_win (col=2, row=2).
    let scrolled = handle_mouse_event(
        MouseEvent {
            kind: MouseKind::ScrollDown,
            column: 2,
            row: 2,
            modifiers: UiKeyModifiers::NONE,
        },
        &mut editor,
        &mut modal,
        &grid,
    );
    assert!(scrolled);
    assert_eq!(editor.active_window_id(), right_win);
    assert_eq!(
        editor.window(left_win).unwrap().top_visual_row,
        VisualRow(3)
    );
    assert_eq!(
        editor.window(right_win).unwrap().top_visual_row,
        VisualRow(3)
    );
}
