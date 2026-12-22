//! The tabline draws tabs that read as tabs: each tab has its own
//! background, a gap in the fill color starts every other tab, and the
//! current tab has a `▎` mark and a bold label.

use std::path::PathBuf;

use ruvi_core::editor::EditorState;
use ruvi_tui::ui::{CellGrid, CellModifiers, UiTheme, gutter_width, render_snapshot_to_grid};

const COLS: u16 = 40;
const ROWS: u16 = 6;

/// Renders three tabs with the middle one current and returns the grid.
fn three_tabs(theme: &UiTheme) -> CellGrid {
    let mut editor = EditorState::new();
    editor.open_text("a", Some(PathBuf::from("a.rs")));
    let _ = editor.new_tab();
    editor.open_text("b", Some(PathBuf::from("b.rs")));
    let _ = editor.new_tab();
    editor.open_text("c", Some(PathBuf::from("c.rs")));
    editor.prev_tab();
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, theme);
    grid
}

/// Tabs ` a.rs `, `▎b.rs ` and ` c.rs ` take columns 0..6, 6..12 and 12..18:
/// the first cell of a tab that is not current is a gap in the fill color,
/// the current one starts with the mark in its own color, and only the
/// current label is bold.
#[test]
fn tabs_are_separated_and_the_current_one_is_marked() {
    let theme = UiTheme::default();
    let grid = three_tabs(&theme);
    assert!(grid.row_text(0).starts_with(" a.rs ▎b.rs  c.rs "));
    let cell = |col| grid.get(0, col).unwrap();
    for gap in [0, 12] {
        assert_eq!(cell(gap).bg, theme.tabline_fill_bg, "gap at {gap}");
    }
    assert_eq!(cell(1).bg, theme.tabline_bg);
    assert_eq!(cell(1).modifiers, CellModifiers::NONE);
    assert_eq!(cell(6).fg, theme.tabline_indicator_fg);
    assert_eq!(cell(6).bg, theme.tabline_active_bg);
    assert_eq!(cell(7).bg, theme.tabline_active_bg);
    assert_eq!(cell(7).modifiers, CellModifiers::BOLD);
    assert_eq!(cell(30).bg, theme.tabline_fill_bg);
}

/// The default theme keeps the current tab, the other tabs and the fill
/// apart, so the current tab never looks like plain text on the row.
#[test]
fn default_theme_gives_every_tabline_part_its_own_background() {
    let theme = UiTheme::default();
    let backgrounds = [
        theme.tabline_active_bg,
        theme.tabline_bg,
        theme.tabline_fill_bg,
    ];
    for (i, a) in backgrounds.iter().enumerate() {
        for b in &backgrounds[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_ne!(theme.tabline_active_bg, theme.bg);
}
