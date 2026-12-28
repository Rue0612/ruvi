//! Inlay hints on the screen: drawn inside the text, in their own colors.

use std::path::PathBuf;

use ruvi_core::coords::ByteIdx;
use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::display_map::InlaySpan;
use ruvi_core::editor::{EditorState, MemoryClipboard, WindowOptions};
use ruvi_tui::ui::{CellGrid, UiTheme, gutter_width, render_snapshot_to_grid};

fn hint(pos: usize, text: &str) -> InlaySpan {
    InlaySpan {
        pos: ByteIdx(pos),
        text: text.into(),
    }
}

fn row(grid: &CellGrid, row: u16) -> String {
    (0..grid.width())
        .map(|c| grid.resolve_grapheme(&grid.get(row, c).unwrap().grapheme))
        .collect()
}

#[test]
fn hints_sit_inside_the_line_and_shift_what_follows() {
    let options = WindowOptions::default();
    let mut editor = EditorState::with_options(options, Box::new(MemoryClipboard::new()));
    let id = editor.open_text("let x = f(1);\n", Some(PathBuf::from("/work/a.rs")));
    let version = editor.buffer(id).unwrap().version();
    editor.set_inlay_hints(id, version, vec![hint(5, ": u8"), hint(10, "n: ")]);
    editor.publish_diagnostics(
        id,
        "test",
        version,
        vec![Diagnostic {
            range: 8..9,
            severity: DiagnosticSeverity::Error,
            message: "boom".to_owned(),
            source: None,
            code: None,
            server: "test".to_owned(),
        }],
    );
    let (cols, rows) = (60, 6);
    editor.sync_visible_viewports(cols, rows, gutter_width);
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(cols, rows);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);

    let line = row(&grid, 0);
    assert!(line.contains("let x: u8 = f(n: 1);    E: boom"), "{line:?}");
    let at = |needle: &str| u16::try_from(line[..line.find(needle).unwrap()].chars().count());
    let cell = |col: u16| grid.get(0, col).unwrap();
    let hint_cell = cell(at(": u8").unwrap());
    assert_eq!(
        (hint_cell.fg, hint_cell.bg),
        (theme.inlay_hint_fg, theme.inlay_hint_bg)
    );
    assert_ne!(cell(at("= f").unwrap()).fg, theme.inlay_hint_fg);
    // The error under `f` moved right with it.
    let under = cell(at("f(n").unwrap());
    assert_eq!(under.underline_color, Some(theme.diagnostic_error_fg));
}
