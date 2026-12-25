#![forbid(unsafe_code)]
//! Regression tests verifying statusline global search match counts with sliced visible highlights.

use std::collections::BTreeMap;
use std::fmt::Write;

use ruvi_core::coords::{BufferRow, CharIdx};
use ruvi_core::editor::EditorState;
use ruvi_core::statusline::{StatuslineSettings, StatuslineStyle};
use ruvi_tui::ui::{CellGrid, UiTheme, gutter_width, render_snapshot_to_grid};

fn row_text(grid: &CellGrid, row: u16) -> String {
    (0..grid.width())
        .filter_map(|col| {
            grid.get(row, col)
                .map(|c| grid.resolve_grapheme(&c.grapheme))
        })
        .collect()
}

#[test]
fn statusline_displays_global_search_count_when_highlights_are_sliced_to_viewport() {
    let mut text = String::new();
    let mut highlights: BTreeMap<BufferRow, Vec<(usize, usize)>> = BTreeMap::new();
    for i in 0..80usize {
        let _ = writeln!(text, "row {i:03} needle end");
        highlights.insert(BufferRow(i), vec![(8, 14)]);
    }

    let mut editor = EditorState::new();
    editor.set_statusline_settings(StatuslineSettings {
        style: StatuslineStyle::Modern,
        ..StatuslineSettings::default()
    });
    editor.open_text(&text, None);
    editor.set_search_highlights(highlights, Some((BufferRow(64), 8, 14)));
    // Place cursor on row 64's match (65th of 80), well past the 20-row viewport.
    let target_char = CharIdx(editor.active_buffer().rope().line_to_char(64) + 8);
    editor.set_cursor(target_char);
    editor.sync_visible_viewports(100, 20, gutter_width);

    let snap = editor.render_snapshot("NORMAL", None, None);
    assert!(
        snap.windows[0].search_highlights.len() <= 22,
        "snapshot should only carry visible rows, got {}",
        snap.windows[0].search_highlights.len()
    );
    assert_eq!(snap.windows[0].search_match_count, Some((65, 80)));

    let mut grid = CellGrid::new(100, 20);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    let statusline = row_text(&grid, 18);
    assert!(
        statusline.contains("65/80"),
        "expected global search count 65/80 in statusline, got: {statusline:?}"
    );
}
