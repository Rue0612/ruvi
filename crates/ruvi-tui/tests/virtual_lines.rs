#![forbid(unsafe_code)]
//! Virtual lines (decision 0031): a window draws them between its buffer's
//! lines, with the buffer's lines pushed down, and after the last line.

use std::collections::BTreeMap;

use ruvi_core::coords::BufferRow;
use ruvi_core::diff::DiffRowKind;
use ruvi_core::editor::{
    EditorState, VirtualLine, VirtualLineKind, WindowOptions, WindowVirtualLines,
};
use ruvi_tui::ui::{CellGrid, UiTheme, render_snapshot_to_grid, viewport_text_size};

const COLS: u16 = 30;
const ROWS: u16 = 10;

fn deleted(text: &str) -> VirtualLine {
    VirtualLine {
        text: text.to_owned(),
        kind: VirtualLineKind::Deleted,
    }
}

#[test]
fn virtual_lines_are_drawn_between_the_lines_and_after_the_last() {
    let mut editor = EditorState::new();
    let buffer = editor.open_text("ONE\ntwo\nTHREE\n", None);
    let (vcols, vrows) = viewport_text_size(COLS, ROWS, 1, &WindowOptions::default());
    editor.set_viewport(vcols, vrows);
    let win = editor.active_window().id;
    let lines = WindowVirtualLines {
        buffer,
        before: BTreeMap::from([
            (BufferRow(0), vec![deleted("one")]),
            (BufferRow(3), vec![deleted("four")]),
        ]),
        row_kinds: BTreeMap::from([(BufferRow(0), DiffRowKind::Added)]),
    };
    assert!(editor.set_window_virtual_lines(win, Some(lines)));
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, &UiTheme::default());
    let rows: Vec<String> = (0..5).map(|r| grid.row_text(r)).collect();
    assert!(rows[0].ends_with("-one"), "{rows:?}");
    assert!(rows[1].ends_with("ONE"), "{rows:?}");
    assert!(rows[2].ends_with("two"), "{rows:?}");
    assert!(rows[3].ends_with("THREE"), "{rows:?}");
    assert!(rows[4].ends_with("-four"), "{rows:?}");
}
