//! The tabline draws tabs that read as tabs: each tab has its own
//! background and starts with a `┃` mark: gray on the other tabs, in its
//! own color on the current tab, whose label is also bold.

use std::path::{Path, PathBuf};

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

/// Tabs `┃a.rs `, `┃b.rs ` and `┃c.rs ` take columns 0..6, 6..12 and 12..18:
/// every tab starts with the mark on its own background, gray on the tabs
/// that are not current, and only the current label is bold.
#[test]
fn tabs_are_separated_and_the_current_one_is_marked() {
    let theme = UiTheme::default();
    let grid = three_tabs(&theme);
    assert!(grid.row_text(0).starts_with("┃a.rs ┃b.rs ┃c.rs "));
    let cell = |col| grid.get(0, col).unwrap();
    for mark in [0, 12] {
        assert_eq!(cell(mark).fg, theme.tabline.inactive_indicator_fg);
        assert_eq!(cell(mark).bg, theme.tabline.bg, "mark at {mark}");
    }
    assert_eq!(cell(1).bg, theme.tabline.bg);
    assert_eq!(cell(1).modifiers, CellModifiers::NONE);
    assert_eq!(cell(6).fg, theme.tabline.indicator_fg);
    assert_eq!(cell(6).bg, theme.tabline.active_bg);
    assert_eq!(cell(7).bg, theme.tabline.active_bg);
    assert_eq!(cell(7).modifiers, CellModifiers::BOLD);
    assert_eq!(cell(30).bg, theme.tabline.fill_bg);
}

/// The preview tab has a dotted mark, the word `preview` and an italic label.
/// Current, its mark and word are gray and not the current tab's color.
#[test]
fn the_preview_tab_is_dotted_and_italic() {
    let theme = UiTheme::default();
    let mut editor = EditorState::new();
    editor.open_text("a", Some(PathBuf::from("a.rs")));
    // A file that is not on disk yet opens empty, and is a preview too.
    editor.open_file(Path::new("/nowhere/p.rs")).unwrap();
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    assert!(grid.row_text(0).starts_with("┃a.rs ┋preview p.rs "));
    let cell = |col| grid.get(0, col).unwrap();
    for gray in [6, 7, 13] {
        assert_eq!(cell(gray).fg, theme.tabline.preview_gray(), "column {gray}");
    }
    assert_eq!(cell(7).modifiers, CellModifiers::NONE);
    assert_eq!(
        cell(15).modifiers,
        CellModifiers::BOLD | CellModifiers::ITALIC
    );
}

/// The default theme keeps the current tab, the other tabs and the fill
/// apart, so the current tab never looks like plain text on the row.
#[test]
fn default_theme_gives_every_tabline_part_its_own_background() {
    let theme = UiTheme::default();
    let backgrounds = [
        theme.tabline.active_bg,
        theme.tabline.bg,
        theme.tabline.fill_bg,
    ];
    for (i, a) in backgrounds.iter().enumerate() {
        for b in &backgrounds[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_ne!(theme.tabline.active_bg, theme.bg);
}
