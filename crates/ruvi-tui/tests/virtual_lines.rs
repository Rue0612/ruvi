#![forbid(unsafe_code)]
//! Virtual lines (decision 0031): a window draws them between its buffer's
//! lines, with the buffer's lines pushed down, and after the last line.

use std::collections::BTreeMap;

use ruvi_core::coords::{BufferRow, CharIdx};
use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::diff::DiffRowKind;
use ruvi_core::editor::{
    EditorState, VirtualLine, VirtualLineKind, VisualSelectionKind, VisualSelectionSnapshot,
    WindowOptions, WindowVirtualLines,
};
use ruvi_core::highlight::HighlightGroup;
use ruvi_core::tx::BufferVersion;
use ruvi_tui::tui::FrameSerializer;
use ruvi_tui::ui::{
    CellGrid, CellModifiers, UiTheme, gutter_width, render_snapshot_to_grid, viewport_text_size,
};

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
    assert!(rows[1].ends_with("+ONE"), "{rows:?}");
    assert!(rows[2].ends_with("two"), "{rows:?}");
    assert!(rows[3].ends_with("THREE"), "{rows:?}");
    assert!(rows[4].ends_with("-four"), "{rows:?}");
}

#[test]
fn diff_gutter_markers_tell_the_kinds_apart_without_color() {
    let theme = UiTheme::default();
    let mut editor = EditorState::new();
    let opts = WindowOptions {
        number: true,
        signcolumn: false,
        cursorline: false,
        list: false,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts);
    editor.open_text("eq\nadd\ndel\nmod\nfil\n", None);
    editor.sync_visible_viewports(30, 8, gutter_width);
    let mut snap = editor.render_snapshot("NORMAL", None, None);
    snap.windows[0].diff_highlights = std::sync::Arc::new(BTreeMap::from([
        (BufferRow(0), DiffRowKind::Equal),
        (BufferRow(1), DiffRowKind::Added),
        (BufferRow(2), DiffRowKind::Deleted),
        (BufferRow(3), DiffRowKind::Modified),
        (BufferRow(4), DiffRowKind::Filler),
    ]));
    let mut grid = CellGrid::new(30, 8);
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    let gutter = gutter_width(5, &snap.windows[0].options);
    let expected = [(0, " "), (1, "+"), (2, "-"), (3, "~"), (4, " ")];
    for (row, ch) in expected {
        let cell = grid.get(row, gutter - 1).unwrap();
        assert_eq!(grid.resolve_grapheme(&cell.grapheme), ch, "row {row}");
        if ch != " " {
            assert_eq!(cell.fg, theme.fg, "row {row} contrast fg");
        }
    }
}

#[test]
fn diff_gutter_markers_respect_gutter_edge_cases() {
    let theme = UiTheme::default();

    // 1. When gutter == 0, diff marker is skipped and does not overwrite text.
    let mut no_gutter_editor = EditorState::new();
    no_gutter_editor.set_window_options(WindowOptions {
        number: false,
        relativenumber: false,
        signcolumn: false,
        foldcolumn: false,
        cursorline: false,
        list: false,
        ..WindowOptions::default()
    });
    no_gutter_editor.open_text("hello\n", None);
    let mut snap = no_gutter_editor.render_snapshot("NORMAL", None, None);
    std::sync::Arc::make_mut(&mut snap.windows[0].diff_highlights)
        .insert(BufferRow(0), DiffRowKind::Added);
    let mut grid = CellGrid::new(20, 4);
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 0).unwrap().grapheme),
        "h"
    );

    // 2. signcolumn-only with both diagnostic sign and mark does not clobber the mark.
    let mut sign_editor = EditorState::new();
    sign_editor.set_window_options(WindowOptions {
        number: false,
        relativenumber: false,
        signcolumn: true,
        foldcolumn: false,
        mark_signs: true,
        cursorline: false,
        list: false,
        ..WindowOptions::default()
    });
    let id = sign_editor.open_text("let x = 1;\n", None);
    assert!(sign_editor.set_mark('q'));
    assert!(sign_editor.publish_diagnostics(
        id,
        "ls",
        BufferVersion::default(),
        vec![Diagnostic {
            range: 4..5,
            severity: DiagnosticSeverity::Error,
            message: "err".to_owned(),
            source: None,
            code: None,
            server: "ls".to_owned(),
        }],
    ));
    let mut snap = sign_editor.render_snapshot("NORMAL", None, None);
    std::sync::Arc::make_mut(&mut snap.windows[0].diff_highlights)
        .insert(BufferRow(0), DiffRowKind::Added);
    let mut grid = CellGrid::new(30, 4);
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 0).unwrap().grapheme),
        "E"
    );
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 1).unwrap().grapheme),
        "q"
    );

    // 3. Wrapped continuation rows omit the diff marker.
    let mut wrap_editor = EditorState::new();
    let wrap_opts = WindowOptions {
        number: true,
        signcolumn: false,
        wrap: true,
        cursorline: false,
        list: false,
        ..WindowOptions::default()
    };
    wrap_editor.set_window_options(wrap_opts.clone());
    wrap_editor.open_text("abcdefghij\n", None);
    let (vcols, vrows) = viewport_text_size(10, 5, 1, &wrap_opts);
    wrap_editor.set_viewport(vcols, vrows);
    let mut snap = wrap_editor.render_snapshot("NORMAL", None, None);
    std::sync::Arc::make_mut(&mut snap.windows[0].diff_highlights)
        .insert(BufferRow(0), DiffRowKind::Modified);
    let mut grid = CellGrid::new(10, 5);
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    let w_gutter = gutter_width(1, &snap.windows[0].options);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, w_gutter - 1).unwrap().grapheme),
        "~"
    );
    assert_eq!(
        grid.resolve_grapheme(&grid.get(1, w_gutter - 1).unwrap().grapheme),
        " "
    );
}

#[test]
fn inline_diff_underline_preserves_syntax_modifiers_and_yields_to_visual() {
    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        number: false,
        signcolumn: false,
        cursorline: false,
        list: false,
        ..WindowOptions::default()
    });
    editor.open_text("// changed comment\n", None);
    let theme = UiTheme::default();

    let mut snap = editor.render_snapshot("NORMAL", None, None);
    std::sync::Arc::make_mut(&mut snap.windows[0].diff_highlights)
        .insert(BufferRow(0), DiffRowKind::Modified);
    snap.windows[0]
        .diff_inline
        .insert(BufferRow(0), vec![(3, 10)]); // "changed"
    snap.windows[0]
        .syntax_highlights
        .insert(BufferRow(0), vec![(0, 18, HighlightGroup::Comment)]);

    let mut grid = CellGrid::new(30, 4);
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    // Non-inline comment cell keeps ITALIC without UNDERLINE.
    let before = grid.get(0, 0).unwrap();
    assert!(before.modifiers.contains(CellModifiers::ITALIC));
    assert!(!before.modifiers.contains(CellModifiers::UNDERLINE));

    // Inline diff comment cell combines ITALIC | UNDERLINE over diff.text_bg.
    let inline_cell = grid.get(0, 3).unwrap();
    assert_eq!(inline_cell.bg, theme.diff.text_bg);
    assert!(inline_cell.modifiers.contains(CellModifiers::ITALIC));
    assert!(inline_cell.modifiers.contains(CellModifiers::UNDERLINE));

    // Visual selection overrides inline diff, so UNDERLINE is not added.
    editor.set_visual_selection(Some(VisualSelectionSnapshot {
        kind: VisualSelectionKind::Char,
        anchor: CharIdx(3),
        cursor: CharIdx(9),
        block_want_eol: false,
    }));
    let mut vis_snap = editor.render_snapshot("VISUAL", None, None);
    std::sync::Arc::make_mut(&mut vis_snap.windows[0].diff_highlights)
        .insert(BufferRow(0), DiffRowKind::Modified);
    vis_snap.windows[0]
        .diff_inline
        .insert(BufferRow(0), vec![(3, 10)]);
    vis_snap.windows[0]
        .syntax_highlights
        .insert(BufferRow(0), vec![(0, 18, HighlightGroup::Comment)]);
    render_snapshot_to_grid(&vis_snap, &mut grid, &theme);

    let vis_cell = grid.get(0, 3).unwrap();
    assert_eq!(vis_cell.bg, theme.visual_bg);
    assert!(vis_cell.modifiers.contains(CellModifiers::MARKED));
    assert!(vis_cell.modifiers.contains(CellModifiers::ITALIC));
    assert!(!vis_cell.modifiers.contains(CellModifiers::UNDERLINE));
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
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(30, 6);
    render_snapshot_to_grid(&snap, &mut grid, &theme);

    assert_eq!(grid.row_text(0).trim_end(), "a    E: bad");
    assert_eq!(grid.row_text(1).trim_end(), "b    W: careful");
    assert_eq!(grid.row_text(2).trim_end(), "c    I: note");
    assert_eq!(grid.row_text(3).trim_end(), "d    H: tip");

    // Pane-edge truncation cuts cleanly without panicking.
    let mut narrow = CellGrid::new(11, 6);
    render_snapshot_to_grid(&snap, &mut narrow, &theme);
    assert_eq!(narrow.row_text(1), "b    W: car");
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
    let theme = UiTheme::default();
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
    assert!(float_output.contains("1. E: bad"));
    assert!(float_output.contains("2. W: also warn"));
    assert_no_color_sgr(float_output);
}

/// A plugin's message shows under its line (decision 0054), not after it.
#[test]
fn a_plugin_message_is_drawn_under_its_line() {
    let mut editor = EditorState::new();
    let buffer = editor.open_text("one\n  two\nsix\n", None);
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let diagnostic = Diagnostic {
        range: 6..9,
        severity: DiagnosticSeverity::Error,
        message: "wrong".to_owned(),
        source: None,
        code: None,
        server: "plugin:demo".to_owned(),
    };
    assert!(editor.publish_diagnostics(buffer, "plugin:demo", BufferVersion(0), vec![diagnostic]));
    // As the frame after a plugin marks a line, with the sizes unchanged.
    editor.sync_diagnostic_lines();
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, &UiTheme::default());
    let rows: Vec<String> = (0..4).map(|r| grid.row_text(r)).collect();
    assert!(rows[1].ends_with("two"), "{rows:?}");
    assert!(rows[2].ends_with("  ╰─ E: wrong"), "{rows:?}");
    assert!(rows[3].ends_with("six"), "{rows:?}");
}

#[test]
fn plugin_diagnostics_wrap_in_narrow_splits_and_stay_readable_under_no_color() {
    let mut editor = EditorState::new();
    let opts = WindowOptions {
        number: false,
        signcolumn: false,
        cursorline: false,
        list: false,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts);
    let buf = editor.open_text("a\nb\n", None);
    editor.sync_visible_viewports(14, 10, gutter_width);
    let mk = |range, severity, msg: &str| Diagnostic {
        range,
        severity,
        message: msg.to_owned(),
        source: None,
        code: None,
        server: "plugin:demo".to_owned(),
    };
    let diags = vec![
        mk(0..1, DiagnosticSeverity::Warn, "alpha beta gamma"),
        mk(2..3, DiagnosticSeverity::Info, "hint"),
    ];
    assert!(editor.publish_diagnostics(buf, "plugin:demo", BufferVersion(0), diags));
    editor.sync_diagnostic_lines();
    let snap = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(14, 10);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    let rows: Vec<_> = (1..=5).map(|r| grid.row_text(r)).collect();
    assert_eq!(rows[0].trim_end(), "╰─ W: alpha");
    assert_eq!(rows[1].trim_end(), "      beta");
    assert_eq!(rows[2].trim_end(), "      gamma");
    assert_eq!(rows[4].trim_end(), "╰─ I: hint");
    let mut ser = FrameSerializer::with_no_color(true);
    let out = std::str::from_utf8(ser.serialize(&grid)).expect("valid UTF-8");
    assert!(out.contains("W: alpha") && out.contains("gamma") && out.contains("I: hint"));
    assert_no_color_sgr(out);
}

#[test]
fn gutter_git_signs_coexist_with_folds_and_fall_back_on_narrow_gutters() {
    use ruvi_core::git_signs::{GitSign, GitSignStyle};
    let theme = UiTheme::default();
    let git_add = GitSignStyle::default().cell(GitSign::Add);
    let mut editor = EditorState::new();
    let mut opts = WindowOptions::default();
    (opts.foldcolumn, opts.cursorline, opts.list) = (true, false, false);
    editor.set_window_options(opts);
    editor.open_text("fn a() {}\n", None);
    let mut snap = editor.render_snapshot("NORMAL", None, None);
    snap.windows[0].fold_markers.insert(BufferRow(0), false);
    snap.windows[0].git_signs.insert(BufferRow(0), git_add);
    let at = |g: &CellGrid, c| {
        g.resolve_grapheme(&g.get(0, c).unwrap().grapheme)
            .to_owned()
    };
    let mut grid = CellGrid::new(20, 4);
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    assert_eq!((at(&grid, 6), at(&grid, 7)), ("▾".into(), "+".into()));
    snap.options.number = false;
    let mut tight = CellGrid::new(4, 4);
    render_snapshot_to_grid(&snap, &mut tight, &theme);
    assert_eq!((at(&tight, 1), at(&tight, 2)), ("+".into(), "▾".into()));
    (
        snap.options.foldcolumn,
        snap.options.signcolumn,
        snap.options.number,
    ) = (false, false, true);
    render_snapshot_to_grid(&snap, &mut grid, &theme);
    assert_eq!(at(&grid, 3), "+");
    (snap.options.signcolumn, snap.options.number) = (true, false);
    let mut narrow = CellGrid::new(2, 4);
    render_snapshot_to_grid(&snap, &mut narrow, &theme);
    assert_eq!(at(&narrow, 0), "+");
    snap.options.signcolumn = false;
    render_snapshot_to_grid(&snap, &mut narrow, &theme);
    assert_eq!(at(&narrow, 0), "f");
}
