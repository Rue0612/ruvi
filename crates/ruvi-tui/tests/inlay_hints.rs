//! Inlay hints on the screen: drawn inside the text, in their own colors.

use std::path::PathBuf;

use ruvi_core::coords::ByteIdx;
use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::display_map::InlaySpan;
use ruvi_core::editor::{EditorState, MemoryClipboard, WindowOptions};
use ruvi_tui::tui::FrameSerializer;
use ruvi_tui::ui::{CellGrid, CellModifiers, UiTheme, gutter_width, render_snapshot_to_grid};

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
    assert!(line.contains("let x: u8 = f(n: 1);    boom"), "{line:?}");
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

#[test]
fn hints_carry_non_color_modifiers_and_survive_no_color() {
    let options = WindowOptions::default();
    let mut editor = EditorState::with_options(options, Box::new(MemoryClipboard::new()));
    let id = editor.open_text("let x = f(1);\n", Some(PathBuf::from("/work/a.rs")));
    let version = editor.buffer(id).unwrap().version();
    editor.set_inlay_hints(id, version, vec![hint(5, ": 型"), hint(10, "n: ")]);

    let (cols, rows) = (60, 6);
    editor.sync_visible_viewports(cols, rows, gutter_width);
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(cols, rows);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);

    let expected_mods = CellModifiers::ITALIC.union(CellModifiers::MARKED_SUBTLE);
    let line = row(&grid, 0);
    assert!(line.contains("let x: 型  = f(n: 1);"), "{line:?}");

    let at =
        |needle: &str| u16::try_from(line[..line.find(needle).unwrap()].chars().count()).unwrap();

    // Every inlay hint cell (including wide CJK primary and continuation cells) carries ITALIC | MARKED_SUBTLE.
    let type_hint_col = at(": 型");
    for offset in 0..4 {
        let cell = grid.get(0, type_hint_col + offset).unwrap();
        assert_eq!(cell.modifiers, expected_mods, "offset {offset}");
    }
    assert!(grid.get(0, type_hint_col + 3).unwrap().is_continuation);

    let param_hint_col = at("n: ");
    for offset in 0..3 {
        let cell = grid.get(0, param_hint_col + offset).unwrap();
        assert_eq!(cell.modifiers, expected_mods, "offset {offset}");
    }

    // Editable code cells do not receive inlay hint modifiers.
    for needle in ["x:", "= f", "1);"] {
        let code_cell = grid.get(0, at(needle)).unwrap();
        assert!(!code_cell.modifiers.contains(CellModifiers::ITALIC));
        assert!(!code_cell.modifiers.contains(CellModifiers::MARKED_SUBTLE));
    }

    // NO_COLOR strips all color SGR sequences while emitting italic + underline for hints.
    let mut no_color_ser = FrameSerializer::with_no_color(true);
    let no_color_out = String::from_utf8(no_color_ser.serialize(&grid).to_vec()).unwrap();
    assert!(
        no_color_out.contains("\x1b[3m\x1b[4m: 型"),
        "expected italic + underline on hint in NO_COLOR output: {no_color_out:?}"
    );
    assert!(
        no_color_out.contains("\x1b[3m\x1b[4mn: "),
        "expected italic + underline on param hint in NO_COLOR output: {no_color_out:?}"
    );
    assert!(!no_color_out.contains("\x1b[38;"));
    assert!(!no_color_out.contains("\x1b[48;"));
    assert!(!no_color_out.contains("\x1b[58;"));

    // Color mode renders italic hints without underline clutter.
    let mut color_ser = FrameSerializer::with_no_color(false);
    let color_out = String::from_utf8(color_ser.serialize(&grid).to_vec()).unwrap();
    assert!(color_out.contains("\x1b[3m"));
    assert!(!color_out.contains("\x1b[4m"));
}
