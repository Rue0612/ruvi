use ruvi_core::editor::KeyHintsPosition;
use ruvi_core::registers::{RegisterEntry, RegisterKind, RegisterName};
use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};

use super::*;

/// The panel after typing `keys`, with `settings`.
fn hints(keys: &str, settings: KeyHintsPanel) -> WhichKey {
    let mut editor = EditorState::new();
    editor.set_key_hints_panel(settings);
    let mut engine = ModalEngine::new();
    engine.set_key_hints_enabled(true);
    engine.set_ai_textobjects(Some(50));
    let ctx = ScopeContext::new(ruvi_core::editor::BufferId(1));
    for &key in KeySequence::parse(keys).unwrap().as_slice() {
        engine.handle_key(key, &ctx);
    }
    let mut wk = WhichKey::new(false);
    wk.show(engine.key_hints().as_ref(), &editor);
    wk
}

fn corner() -> KeyHintsPanel {
    KeyHintsPanel {
        position: KeyHintsPosition::Corner,
        rows: 0,
    }
}

fn screen(cols: u16, rows: u16, cursor: Option<(u16, u16)>) -> Screen {
    Screen { cols, rows, cursor }
}

fn drawn(wk: &WhichKey, cols: u16, rows: u16) -> Vec<String> {
    let mut grid = CellGrid::new(cols, rows);
    wk.render(&mut grid, &UiTheme::default());
    (0..rows)
        .map(|r| grid.row_text(r).trim_end().to_owned())
        .collect()
}

fn wheel(kind: MouseKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: ruvi_tui::ui::KeyModifiers::default(),
    }
}

#[test]
fn band_has_four_rows_of_keys_above_the_command_line() {
    let wk = hints("di", KeyHintsPanel::default());
    let panel = wk.place(screen(104, 24, None)).unwrap();
    assert_eq!((panel.left, panel.width), (0, 104));
    assert_eq!((panel.key_rows, panel.top + panel.height), (4, 23));
    let lines = drawn(&wk, 104, 24);
    let title = &lines[usize::from(panel.top) + 1];
    assert!(title.contains("di  Delete inside  "), "{lines:#?}");
    assert!(title.ends_with("Bksp back   Esc close"), "{lines:#?}");
    assert_eq!(lines[23], "", "the command line stays the editor's");
}

#[test]
fn leader_lists_groups_last_and_names_the_key() {
    let wk = hints("<leader>", KeyHintsPanel::default());
    crate::features::readable_tests::assert_reads("the key hints", |grid, theme| {
        wk.render(grid, theme);
    });
    let text = drawn(&wk, 140, 30).join("\n");
    assert!(text.contains("<leader>  "), "{text}");
    assert!(text.contains("u  +[U]I toggle"), "{text}");
    assert!(wk.entries.last().unwrap().group);
}

#[test]
fn registers_show_their_contents() {
    let mut editor = EditorState::new();
    editor.registers_mut().set(
        RegisterName::Named('a'),
        RegisterEntry {
            text: "hello\nworld\n".into(),
            kind: RegisterKind::Linewise,
            block_width: None,
        },
    );
    let mut engine = ModalEngine::new();
    engine.set_key_hints_enabled(true);
    engine.handle_key(
        KeyPress::char('"'),
        &ScopeContext::new(ruvi_core::editor::BufferId(1)),
    );
    let mut wk = WhichKey::new(true);
    wk.show(engine.key_hints().as_ref(), &editor);
    assert_eq!(wk.entries[0].desc, "hello↵world");
    assert_eq!((wk.keys.as_str(), wk.title), ("\"", "Registers"));
}

#[test]
fn key_labels_and_typed_keys() {
    assert_eq!(key_label(KeyPress::ctrl('w'), true), "󰘴 w");
    assert_eq!(key_label(KeyPress::char(' '), true), "󱁐");
    assert_eq!(key_label(KeyPress::ctrl('w'), false), "<C-w>");
    assert_eq!(typed_keys("<Space>u", KeyPress::char(' ')), "<leader> u");
    assert_eq!(typed_keys(",", KeyPress::char(',')), "<leader>");
    assert_eq!(typed_keys("di", KeyPress::char(' ')), "di");
}

#[test]
fn a_narrow_screen_still_says_what_is_hidden() {
    for settings in [KeyHintsPanel::default(), corner()] {
        let wk = hints("di", settings);
        let total = wk.entries.len();
        let shown = wk.place(screen(45, 16, None)).unwrap().per_page();
        assert!(shown < total);
        let text = drawn(&wk, 45, 16).join("\n");
        assert!(text.contains(&format!("1–{shown} of {total}")), "{text}");
        assert!(text.contains("Ctrl-d more"), "{text}");
    }
}

#[test]
fn ctrl_d_and_ctrl_u_walk_the_whole_list() {
    let mut wk = hints("di", KeyHintsPanel::default());
    let at = screen(45, 16, None);
    let per_page = wk.place(at).unwrap().per_page();
    let total = wk.entries.len();
    for _ in 0..total {
        assert!(wk.scroll_key(KeyPress::ctrl('d'), at));
    }
    let text = drawn(&wk, 45, 16).join("\n");
    let first = (total - 1) / per_page * per_page + 1;
    assert!(
        text.contains(&format!("{first}–{total} of {total}")),
        "{text}"
    );
    assert!(text.contains("Ctrl-u up"), "{text}");
    for _ in 0..total {
        wk.scroll_key(KeyPress::ctrl('u'), at);
    }
    assert_eq!(wk.page, 0);
    assert!(!wk.scroll_key(KeyPress::char('d'), at));
    assert!(!wk.scroll_key(KeyPress::ctrl('d'), screen(200, 40, None)));
}

#[test]
fn the_wheel_scrolls_only_over_the_panel() {
    let mut wk = hints("di", corner());
    let at = screen(100, 16, None);
    let panel = wk.place(at).unwrap();
    assert!(!wk.wheel(wheel(MouseKind::ScrollDown, 0, panel.top), at));
    assert_eq!(wk.page, 0);
    assert!(wk.wheel(wheel(MouseKind::ScrollDown, 99, panel.top), at));
    assert_eq!(wk.page, 1);
    assert!(wk.wheel(wheel(MouseKind::ScrollUp, 99, panel.top), at));
    assert_eq!(wk.page, 0);
}

#[test]
fn the_panel_never_covers_the_cursor_row() {
    for settings in [KeyHintsPanel::default(), corner()] {
        let wk = hints("di", settings);
        for rows in 8..=30 {
            for row in 0..rows - 1 {
                let panel = wk.place(screen(100, rows, Some((row, 99)))).unwrap();
                assert!(
                    !panel.contains(99, row),
                    "{rows} rows, cursor {row}: {panel:?}"
                );
                assert!(panel.height <= rows / 2, "{rows} rows: {panel:?}");
            }
        }
    }
}

#[test]
fn the_corner_box_keeps_the_status_line_and_takes_the_rows_option() {
    let wk = hints("di", corner());
    let panel = wk.place(screen(100, 40, Some((0, 0)))).unwrap();
    assert_eq!(
        (panel.top + panel.height, panel.left + panel.width),
        (38, 100)
    );
    assert_eq!((panel.cols, panel.key_rows), (2, 12));
    let wk = hints(
        "di",
        KeyHintsPanel {
            rows: 6,
            ..corner()
        },
    );
    assert_eq!(wk.place(screen(100, 40, None)).unwrap().key_rows, 6);
}

#[test]
fn text_is_cut_and_never_passes_the_edges() {
    let wk = hints("<leader>", KeyHintsPanel::default());
    let lines = drawn(&wk, 24, 20);
    assert!(lines.iter().any(|l| l.contains('…')), "{lines:#?}");
}

#[test]
fn the_grids_cursor_is_left_uncovered() {
    let wk = hints("di", KeyHintsPanel::default());
    let mut grid = CellGrid::new(100, 28);
    grid.set_cursor(Some((4, 80)), ruvi_tui::ui::CursorShape::Block);
    wk.render(&mut grid, &UiTheme::default());
    assert_eq!(grid.row_text(4).trim(), "", "line 5 was covered");
    assert_ne!(grid.row_text(21).trim(), "", "the band left the bottom");
}
