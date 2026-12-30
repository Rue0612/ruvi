#![forbid(unsafe_code)]
//! Breakpoints in the sign column (`:help debug`).

use std::path::PathBuf;

use ruvi_core::breakpoints::Breakpoint;
use ruvi_core::editor::{EditorState, WindowOptions};
use ruvi_tui::ui::{CellGrid, UiTheme, render_snapshot_to_grid};

#[test]
fn each_kind_of_breakpoint_has_its_sign_and_color_before_a_mark() {
    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        signcolumn: true,
        mark_signs: true,
        ..WindowOptions::default()
    });
    let id = editor.open_text("a\nb\nc\n", Some(PathBuf::from("/nowhere/f.rs")));
    assert!(editor.set_mark('q'));
    let conditional = Breakpoint {
        condition: Some("b == 3".to_owned()),
        ..Breakpoint::default()
    };
    let log = Breakpoint {
        message: Some("i={i}".to_owned()),
        ..Breakpoint::default()
    };
    editor.set_breakpoint(id, 0, Some(Breakpoint::default()));
    editor.set_breakpoint(id, 1, Some(conditional));
    editor.set_breakpoint(id, 2, Some(log));

    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(30, 6);
    let theme = UiTheme::default();
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    let signs: Vec<String> = (0..3)
        .map(|row| grid.row_text(row).chars().take(2).collect())
        .collect();
    assert_eq!(signs, ["●q", "◆ ", "◇ "]);
    let colors = [0, 1, 2].map(|row| grid.get(row, 0).unwrap().fg);
    let debug = theme.debug;
    assert_eq!(colors, [debug.breakpoint, debug.condition, debug.log]);
}
