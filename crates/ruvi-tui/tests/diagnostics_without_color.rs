//! Without colors (`NO_COLOR`) the severity of a diagnostic is written.

#![forbid(unsafe_code)]

use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::editor::{EditorState, WindowOptions};
use ruvi_core::tx::BufferVersion;
use ruvi_tui::tui::FrameSerializer;
use ruvi_tui::ui::{CellGrid, CellModifiers, UiTheme, render_snapshot_to_grid};

fn theme_without_colors() -> UiTheme {
    UiTheme {
        no_color: true,
        ..UiTheme::default()
    }
}

fn assert_no_color_sgr(output: &str) {
    assert!(!output.contains("\x1b[38;"), "unexpected fg color SGR");
    assert!(!output.contains("\x1b[48;"), "unexpected bg color SGR");
    assert!(
        !output.contains("\x1b[58;"),
        "unexpected underline color SGR"
    );
}

#[test]
fn diagnostic_virtual_text_uses_severity_prefixes_and_truncates_at_edge() {
    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        number: false,
        signcolumn: false,
        cursorline: false,
        list: false,
        ..WindowOptions::default()
    });
    let id = editor.open_text("a\nb\nc\nd\n", None);
    let mk = |range, severity, message: &str| Diagnostic {
        range,
        severity,
        message: message.to_owned(),
        source: None,
        code: None,
        server: "ls".to_owned(),
    };
    assert!(editor.publish_diagnostics(
        id,
        "ls",
        BufferVersion::default(),
        vec![
            mk(0..1, DiagnosticSeverity::Error, "bad"),
            mk(2..3, DiagnosticSeverity::Warn, "careful"),
            mk(4..5, DiagnosticSeverity::Info, "note"),
            mk(6..7, DiagnosticSeverity::Hint, "tip"),
        ],
    ));
    let snap = editor.render_snapshot("NORMAL", None, None);
    let theme = theme_without_colors();
    let mut grid = CellGrid::new(30, 6);
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    assert_eq!(grid.row_text(0).trim_end(), "a    E: bad");
    assert_eq!(grid.row_text(1).trim_end(), "b    W: careful");
    assert_eq!(grid.row_text(2).trim_end(), "c    I: note");
    assert_eq!(grid.row_text(3).trim_end(), "d    H: tip");

    // Pane-edge truncation cuts cleanly without panicking.
    let mut narrow = CellGrid::new(11, 6);
    render_snapshot_to_grid(&snap, &mut narrow, &theme);
    assert_eq!(narrow.row_text(1), "b    W: ca\u{2026}");
}

#[test]
fn diagnostic_underlines_and_float_are_distinguishable_under_no_color() {
    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        number: false,
        signcolumn: false,
        cursorline: false,
        list: false,
        ..WindowOptions::default()
    });
    let id = editor.open_text("err\nwrn\ninf\nhnt\n", None);
    let mk = |range, severity, message: &str| Diagnostic {
        range,
        severity,
        message: message.to_owned(),
        source: None,
        code: None,
        server: "ls".to_owned(),
    };
    assert!(editor.publish_diagnostics(
        id,
        "ls",
        BufferVersion::default(),
        vec![
            mk(0..3, DiagnosticSeverity::Error, "bad"),
            mk(4..7, DiagnosticSeverity::Warn, "careful"),
            mk(8..11, DiagnosticSeverity::Info, "note"),
            mk(12..15, DiagnosticSeverity::Hint, "tip"),
        ],
    ));
    let snap = editor.render_snapshot("NORMAL", None, None);
    let theme = theme_without_colors();
    let mut grid = CellGrid::new(40, 10);
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    let err_cell = grid.get(0, 0).unwrap();
    assert!(err_cell.modifiers.contains(CellModifiers::UNDERCURL));
    assert!(!err_cell.modifiers.contains(CellModifiers::UNDERLINE));
    assert_eq!(err_cell.underline_color, Some(theme.diagnostic_error_fg));

    let warn_cell = grid.get(1, 0).unwrap();
    assert!(warn_cell.modifiers.contains(CellModifiers::UNDERLINE));
    assert!(!warn_cell.modifiers.contains(CellModifiers::UNDERCURL));
    assert_eq!(warn_cell.underline_color, Some(theme.diagnostic_warn_fg));

    for row in [2, 3] {
        let cell = grid.get(row, 0).unwrap();
        assert!(!cell.modifiers.contains(CellModifiers::UNDERCURL));
        assert!(!cell.modifiers.contains(CellModifiers::UNDERLINE));
    }

    let mut serializer = FrameSerializer::with_no_color(true);
    let inline_output =
        std::str::from_utf8(serializer.serialize(&grid)).expect("valid UTF-8 ANSI frame");
    for expected in [
        "\x1b[4:3m",
        "\x1b[4m",
        "E: bad",
        "W: careful",
        "I: note",
        "H: tip",
    ] {
        assert!(inline_output.contains(expected), "missing {expected:?}");
    }
    assert_no_color_sgr(inline_output);

    assert!(editor.publish_diagnostics(
        id,
        "ls2",
        BufferVersion::default(),
        vec![mk(0..3, DiagnosticSeverity::Warn, "also warn")],
    ));
    assert!(editor.open_diagnostic_float(true));
    let float_snap = editor.render_snapshot("NORMAL", None, None);
    let mut float_grid = CellGrid::new(48, 12);
    render_snapshot_to_grid(&float_snap, &mut float_grid, &theme);

    let mut float_serializer = FrameSerializer::with_no_color(true);
    let float_output = std::str::from_utf8(float_serializer.serialize(&float_grid))
        .expect("valid UTF-8 ANSI frame");
    assert!(float_output.contains("E: bad"));
    assert!(float_output.contains("W: also warn"));
    assert_no_color_sgr(float_output);
}
