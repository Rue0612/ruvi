use ruvi_modal::{KeySequence, ModalEngine, ScopeContext};
use ruvi_tui::ui::CursorShape;

use super::*;

fn press(engine: &mut ModalEngine, notation: &str) {
    let ctx = ScopeContext::new(ruvi_core::editor::BufferId(1));
    for &key in KeySequence::parse(notation).unwrap().as_slice() {
        engine.handle_key(key, &ctx);
    }
}

fn screen(grid: &CellGrid) -> Vec<String> {
    (0..grid.height())
        .map(|r| grid.row_text(r).trim_end().to_owned())
        .collect()
}

#[test]
fn leader_popup_sits_above_the_command_line_with_groups_last() {
    let editor = EditorState::new();
    let mut engine = ModalEngine::new();
    engine.set_key_hints_enabled(true);
    press(&mut engine, "<leader>");
    let mut wk = WhichKey::new(false);
    wk.show(engine.key_hints().as_ref(), &editor);
    let mut grid = CellGrid::new(60, 12);
    wk.render(&mut grid, &UiTheme::default());
    let lines = screen(&grid);
    // 60 cols - 4 padding = 56: two columns of 20 + 3 spacing, two rows.
    assert!(lines[11].starts_with("<leader> "), "{lines:#?}");
    assert!(lines[11].ends_with("<esc> close  <bs> back"), "{lines:#?}");
    // The long `<leader>q` description makes a single column.
    assert_eq!(lines[3], "");
    assert_eq!(lines[4], "  k ➜ [K]eep this tab", "{lines:#?}");
    assert_eq!(lines[5], "  O ➜ Open all folds", "{lines:#?}");
    assert_eq!(
        lines[6], "  q ➜ Open diagnostic [Q]uickfix list",
        "{lines:#?}"
    );
    assert_eq!(lines[7], "  z ➜ Toggle [Z]fold", "{lines:#?}");
    assert_eq!(lines[8], "  Z ➜ Close all folds", "{lines:#?}");
    assert_eq!(lines[9], "  u ➜ +[U]I toggle", "{lines:#?}");
    assert_eq!(lines[10], "");
    wk.show(None, &editor);
    assert!(!wk.is_visible());
}

#[test]
fn registers_show_their_contents() {
    let mut editor = EditorState::new();
    editor.registers_mut().set(
        RegisterName::Named('a'),
        ruvi_core::registers::RegisterEntry {
            text: "hello\nworld\n".into(),
            kind: ruvi_core::registers::RegisterKind::Linewise,
            block_width: None,
        },
    );
    let mut engine = ModalEngine::new();
    engine.set_key_hints_enabled(true);
    press(&mut engine, "\"");
    let mut wk = WhichKey::new(true);
    wk.show(engine.key_hints().as_ref(), &editor);
    assert_eq!(
        wk.entries,
        vec![Entry {
            key: "a".into(),
            desc: "hello↵world".into(),
            group: false,
            value: true
        }]
    );
    assert_eq!(wk.breadcrumb, vec!["\""]);
}

#[test]
fn nerd_font_key_labels_and_scrolling() {
    assert_eq!(key_label(KeyPress::ctrl('w'), true), "󰘴 w");
    assert_eq!(key_label(KeyPress::char(' '), true), "󱁐");
    assert_eq!(key_label(KeyPress::ctrl('w'), false), "<C-w>");
    assert_eq!(
        breadcrumb("<Space>u", KeyPress::char(' ')),
        vec!["<leader>", "u"]
    );
    assert_eq!(breadcrumb(",u", KeyPress::char(',')), vec!["<leader>", "u"]);

    let editor = EditorState::new();
    let mut engine = ModalEngine::new();
    engine.set_key_hints_enabled(true);
    press(&mut engine, "d");
    let mut wk = WhichKey::new(false);
    wk.show(engine.key_hints().as_ref(), &editor);
    // 40 motions in a 30x8 screen overflow: <C-d> scrolls, <C-u> back.
    assert!(wk.scroll_key(KeyPress::ctrl('d'), (30, 8)));
    assert!(wk.scroll > 0);
    assert!(wk.scroll_key(KeyPress::ctrl('u'), (30, 8)));
    assert_eq!(wk.scroll, 0);
    assert!(!wk.scroll_key(KeyPress::char('d'), (30, 8)));
    let mut grid = CellGrid::new(30, 8);
    wk.render(&mut grid, &UiTheme::default());
    assert!(screen(&grid)[7].contains("<c-d> scroll down") || screen(&grid)[7].starts_with('d'));
}

/// The `<leader>` panel drawn with the cursor at `(row, col)`.
fn leader_popup_with_cursor(row: u16, col: u16) -> Vec<String> {
    let mut engine = ModalEngine::new();
    engine.set_key_hints_enabled(true);
    press(&mut engine, "<leader>");
    let mut wk = WhichKey::new(false);
    wk.show(engine.key_hints().as_ref(), &EditorState::new());
    let mut grid = CellGrid::new(60, 20);
    grid.set_cursor(Some((row, col)), CursorShape::Block);
    wk.render(&mut grid, &UiTheme::default());
    screen(&grid)
}

#[test]
fn popup_stays_at_the_bottom_when_only_the_cursor_column_is_large() {
    // Cursor on the first line, past column 11, the row the panel starts on: moving up would cover it.
    let lines = leader_popup_with_cursor(0, 15);
    assert_eq!(lines[0], "", "{lines:#?}");
    assert!(lines[17].starts_with("  u "), "{lines:#?}");
}

#[test]
fn popup_moves_to_the_top_when_it_would_cover_the_cursor_row() {
    // Cursor near the bottom, in the first column.
    let lines = leader_popup_with_cursor(17, 0);
    assert_eq!(lines[17], "", "{lines:#?}");
    assert!(lines[1].starts_with("  "), "{lines:#?}");
}
