//! The close icon after each tab's label: room kept on every tab, the icon
//! shown on the tabs `tab_close_button` picks, and clicks on it.

use std::path::PathBuf;

use ruvi_core::editor::{EditorState, TabClose, TabCloseButton, TabId, TabSnapshot};
use ruvi_tui::ui::{
    CellGrid, UiTheme, gutter_width, render_snapshot_to_grid, tabline_hit_test,
    tabline_tab_close_hit,
};

const COLS: u16 = 40;
const ROWS: u16 = 6;

fn close(button: TabCloseButton) -> TabClose {
    TabClose {
        button,
        icon: "x".to_owned(),
        padding: 1,
    }
}

/// Three tabs `a.rs`, `b.rs` (current) and `c.rs`, with `a.rs` under the
/// mouse when `hover_first`.
fn editor_with_tabs(button: TabCloseButton, hover_first: bool) -> (EditorState, Vec<TabId>) {
    let mut editor = EditorState::new();
    editor.open_text("a", Some(PathBuf::from("a.rs")));
    let first = editor.active_tab_id();
    let second = editor.new_tab();
    editor.open_text("b", Some(PathBuf::from("b.rs")));
    let third = editor.new_tab();
    editor.open_text("c", Some(PathBuf::from("c.rs")));
    editor.prev_tab();
    editor.set_tab_close(close(button));
    let _ = editor.set_hovered_tab(hover_first.then_some(first));
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    (editor, vec![first, second, third])
}

fn row(editor: &EditorState, theme: &UiTheme) -> (String, CellGrid) {
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, theme);
    (grid.row_text(0), grid)
}

/// The icon goes in the blanks after a name, so tabs sit in the same place
/// with or without the mouse. The tab under the mouse is a block with a
/// stripe, in its own colors.
#[test]
fn hover_shows_the_icon_without_moving_tabs() {
    let theme = UiTheme::default();
    let (still, _) = editor_with_tabs(TabCloseButton::Hover, false);
    let (hover, _) = editor_with_tabs(TabCloseButton::Hover, true);
    let (still_row, _) = row(&still, &theme);
    let (hover_row, grid) = row(&hover, &theme);
    assert!(
        still_row.starts_with("  a.rs   ┃ b.rs     c.rs"),
        "{still_row:?}"
    );
    assert!(
        hover_row.starts_with("┃ a.rs x ┃ b.rs     c.rs"),
        "{hover_row:?}"
    );
    let icon = grid.get(0, 7).unwrap();
    assert_eq!(icon.fg, theme.tabline.close_fg);
    assert_eq!(icon.bg, theme.tabline.hover_bg);
    let name = grid.get(0, 2).unwrap();
    assert_eq!(name.bg, theme.tabline.hover_bg);
    assert_eq!(name.fg, theme.tabline.hover_text());
    assert_eq!(grid.get(0, 20).unwrap().bg, theme.tabline.bg);
}

#[test]
fn current_and_all_modes_pick_their_tabs() {
    let theme = UiTheme::default();
    let (current, _) = editor_with_tabs(TabCloseButton::Current, false);
    let (all, _) = editor_with_tabs(TabCloseButton::All, false);
    assert!(
        row(&current, &theme)
            .0
            .starts_with("  a.rs   ┃ b.rs x   c.rs")
    );
    assert!(
        row(&all, &theme)
            .0
            .starts_with("  a.rs x ┃ b.rs x   c.rs x")
    );
}

#[test]
fn never_shows_no_icon() {
    let (editor, _) = editor_with_tabs(TabCloseButton::Never, true);
    assert!(
        row(&editor, &UiTheme::default())
            .0
            .starts_with("┃ a.rs   ┃ b.rs     c.rs")
    );
}

/// A click on a tab's icon names that tab, not a switch; the label still
/// switches, and nothing sits in the last column.
#[test]
fn icon_clicks_name_their_tab() {
    let (editor, ids) = editor_with_tabs(TabCloseButton::Hover, true);
    let tabs = editor.tab_snapshots();
    let tc = editor.tab_close();
    assert_eq!(tabline_tab_close_hit(&tabs, tc, COLS, 7, 0), Some(ids[0]));
    assert_eq!(tabline_tab_close_hit(&tabs, tc, COLS, 25, 0), Some(ids[2]));
    assert_eq!(tabline_tab_close_hit(&tabs, tc, COLS, 6, 0), None);
    assert_eq!(tabline_tab_close_hit(&tabs, tc, COLS, 7, 1), None);
    assert_eq!(tabline_hit_test(&tabs, tc, COLS, 2, 0), Some(ids[0]));
    assert_eq!(tabline_hit_test(&tabs, tc, COLS, COLS - 1, 0), None);
    let never = close(TabCloseButton::Never);
    assert_eq!(tabline_tab_close_hit(&tabs, &never, COLS, 7, 0), None);
}

/// Narrow terminal: only the current tab fits, with no count of the other.
#[test]
fn narrow_tabline_hit_tests_match_the_layout() {
    let tab = |id, label: &str, active, dirty| TabSnapshot {
        id: TabId(id),
        label: label.to_owned(),
        active,
        dirty,
        errors: 0,
        hovered: false,
        preview: false,
        preview_word: "",
    };
    let narrow_tabs = vec![tab(1, "abcdef", true, false), tab(2, "xyz", false, true)];
    let tc = TabClose::hidden();
    assert_eq!(
        tabline_hit_test(&narrow_tabs, &tc, 12, 0, 0),
        Some(TabId(1))
    );
    assert_eq!(
        tabline_hit_test(&narrow_tabs, &tc, 12, 5, 0),
        Some(TabId(1))
    );
    assert_eq!(tabline_hit_test(&narrow_tabs, &tc, 12, 11, 0), None);
}
