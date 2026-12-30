//! The panel beside the windows: where it is drawn, and the statusline that
//! runs under it.

use ruvi_core::editor::EditorState;
use ruvi_tui::ui::{CellGrid, CellModifiers, UiTheme, gutter_width, render_snapshot_with_panel};

const PANEL: u16 = 30;

fn row_text(grid: &CellGrid, row: u16) -> String {
    (0..grid.width())
        .filter_map(|col| grid.get(row, col))
        .map(|cell| grid.resolve_grapheme(&cell.grapheme).to_string())
        .collect()
}

fn frame(cols: u16, rows: u16) -> CellGrid {
    let mut editor = EditorState::new();
    editor.set_side_panel(Some(PANEL));
    editor.sync_visible_viewports(cols, rows, gutter_width);
    let snapshot = editor.render_snapshot("NORMAL", None, Some("a message"));
    let mut grid = CellGrid::new(cols, rows);
    let theme = UiTheme::default();
    render_snapshot_with_panel(&snapshot, &mut grid, &theme, |grid| {
        if let Some(panel) = editor.side_panel(cols, rows) {
            for row in panel.row..panel.row + panel.height {
                for col in 0..panel.width {
                    let none = CellModifiers::NONE;
                    grid.set_cell_with_char(row, col, 'P', theme.fg, theme.bg, None, none);
                }
            }
        }
    });
    grid
}

#[test]
fn the_statusline_and_messages_run_under_the_panel() {
    let grid = frame(100, 24);
    let panel = "P".repeat(usize::from(PANEL));
    for row in 0..22 {
        let text = row_text(&grid, row);
        assert!(text.starts_with(&panel) && !text[30..].contains('P'));
    }
    assert!(!row_text(&grid, 22).contains(&panel));
    assert!(row_text(&grid, 23).starts_with("a message"));
    let (_, col) = grid.cursor_pos().expect("the cursor is in the window");
    assert!(col >= PANEL);
}

#[test]
fn a_narrow_screen_keeps_every_column_for_the_window() {
    let grid = frame(50, 24);
    assert!((0..24).all(|row| !row_text(&grid, row).contains('P')));
}
