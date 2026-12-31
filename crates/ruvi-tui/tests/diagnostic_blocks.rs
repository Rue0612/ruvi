//! The messages of diagnostics, drawn as blocks or as plain text
//! (`diagnostic_style` in the options, `diagnostic_blocks` in a theme).

#![forbid(unsafe_code)]

use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity};
use ruvi_core::editor::BufferId;
use ruvi_core::editor::{EditorState, WindowOptions};
use ruvi_core::tx::BufferVersion;
use ruvi_tui::ui::{CellGrid, Color, UiTheme, render_snapshot_to_grid};

const ROWS: u16 = 8;

fn editor(text: &str, blocks: impl Into<Option<bool>>) -> (EditorState, BufferId) {
    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        number: false,
        signcolumn: false,
        cursorline: true,
        list: false,
        diagnostic_blocks: blocks.into(),
        ..WindowOptions::default()
    });
    let id = editor.open_text(text, None);
    (editor, id)
}

fn publish(
    editor: &mut EditorState,
    id: BufferId,
    server: &str,
    found: &[(DiagnosticSeverity, &str)],
) {
    let found = found.iter().map(|&(severity, message)| Diagnostic {
        range: 0..1,
        severity,
        message: message.to_owned(),
        source: None,
        code: None,
        server: server.to_owned(),
    });
    let found = found.collect();
    assert!(editor.publish_diagnostics(id, server, BufferVersion::default(), found));
}

fn draw(editor: &mut EditorState, cols: u16) -> CellGrid {
    draw_with(editor, cols, &UiTheme::default())
}

fn draw_with(editor: &mut EditorState, cols: u16, theme: &UiTheme) -> CellGrid {
    editor.sync_visible_viewports(cols, ROWS, |_, _| 0);
    editor.sync_diagnostic_lines();
    let mut grid = CellGrid::new(cols, ROWS);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    render_snapshot_to_grid(&snapshot, &mut grid, theme);
    grid
}

/// The columns of `row` whose fill is `bg`.
fn filled(grid: &CellGrid, row: u16, bg: Color) -> Vec<u16> {
    let cols = 0..grid.width();
    cols.filter(|&col| grid.get(row, col).unwrap().bg == bg)
        .collect()
}

#[test]
fn a_message_is_a_block_with_a_blank_at_each_side() {
    let (mut editor, id) = editor("a\n", true);
    publish(
        &mut editor,
        id,
        "ls",
        &[
            (DiagnosticSeverity::Error, "bad"),
            (DiagnosticSeverity::Warn, "hm"),
        ],
    );
    let grid = draw(&mut editor, 30);
    let theme = UiTheme::default();
    assert_eq!(grid.row_text(0).trim_end(), "a    bad   hm");
    let (text, fill) = theme.diagnostic_block(DiagnosticSeverity::Error);
    assert_eq!(filled(&grid, 0, fill), [4, 5, 6, 7, 8]);
    assert_eq!(grid.get(0, 5).unwrap().fg, text);
    let (_, fill) = theme.diagnostic_block(DiagnosticSeverity::Warn);
    assert_eq!(filled(&grid, 0, fill), [10, 11, 12, 13]);
    // Between them, the line of the cursor goes on.
    assert_eq!(grid.get(0, 9).unwrap().bg, theme.cursorline_bg);
}

#[test]
fn a_block_that_does_not_fit_ends_in_the_cut_mark_at_the_edge() {
    let (mut editor, id) = editor("a\n", true);
    publish(
        &mut editor,
        id,
        "ls",
        &[(DiagnosticSeverity::Error, "careful")],
    );
    let grid = draw(&mut editor, 10);
    let (_, fill) = UiTheme::default().diagnostic_block(DiagnosticSeverity::Error);
    assert_eq!(grid.row_text(0), "a    care\u{2026}");
    assert_eq!(filled(&grid, 0, fill), [4, 5, 6, 7, 8, 9]);
}

#[test]
fn without_blocks_a_message_is_text_on_the_background_of_its_line() {
    let (mut editor, id) = editor("a\n", false);
    publish(&mut editor, id, "ls", &[(DiagnosticSeverity::Error, "bad")]);
    let grid = draw(&mut editor, 30);
    let theme = UiTheme::default();
    assert_eq!(grid.row_text(0).trim_end(), "a    bad");
    let cell = grid.get(0, 5).unwrap();
    assert_eq!(
        (cell.fg, cell.bg),
        (theme.diagnostic_error_fg, theme.cursorline_bg)
    );
}

/// A long message leaves room for the blank after it.
#[test]
fn a_message_that_wraps_keeps_the_blank_at_the_edge() {
    let (mut editor, id) = editor("a\n", true);
    let found = [(DiagnosticSeverity::Error, "1234567890 1234567890 12345")];
    publish(&mut editor, id, "plugin:demo", &found);
    let cols = 28;
    let grid = draw(&mut editor, cols);
    let (_, fill) = UiTheme::default().diagnostic_block(DiagnosticSeverity::Error);
    assert_eq!(filled(&grid, 1, fill).last(), Some(&(cols - 1)));
    let last_text = grid.row_text(1).trim_end().chars().count();
    assert_eq!(last_text, usize::from(cols) - 1);
}

/// The lines of a message under its line are one block, as wide as the
/// longest, and the line that leads to it is outside.
#[test]
fn a_message_under_its_line_is_one_block() {
    let (mut with, id) = editor("a\nb\n", true);
    let found = [(DiagnosticSeverity::Error, "a long one\nshort")];
    publish(&mut with, id, "plugin:demo", &found);
    let grid = draw(&mut with, 40);
    let theme = UiTheme::default();
    let (text, fill) = theme.diagnostic_block(DiagnosticSeverity::Error);
    assert_eq!(
        grid.row_text(1).trim_end(),
        "\u{2570}\u{2500} E: a long one"
    );
    assert_eq!(grid.row_text(2).trim_end(), "      short");
    let block: Vec<u16> = (2..17).collect();
    assert_eq!(filled(&grid, 1, fill), block);
    assert_eq!(filled(&grid, 2, fill), block);
    assert_eq!(grid.get(1, 0).unwrap().fg, theme.diagnostic_error_fg);
    assert_eq!(grid.get(1, 3).unwrap().fg, text);

    let (mut without, id) = editor("a\nb\n", false);
    publish(&mut without, id, "plugin:demo", &found);
    let plain = draw(&mut without, 40);
    assert_eq!(plain.row_text(1), grid.row_text(1));
    assert_eq!(filled(&plain, 1, fill), [0u16; 0]);
    assert_eq!(plain.get(1, 3).unwrap().fg, theme.diagnostic_error_fg);
}

#[test]
fn the_theme_decides_when_the_options_do_not_say() {
    let mut with_blocks = UiTheme::default();
    with_blocks.diagnostic_blocks.shown = true;
    let without = UiTheme::default();
    let (_, fill) = without.diagnostic_block(DiagnosticSeverity::Error);
    for (choice, theme, shown) in [
        (None, &without, false),
        (None, &with_blocks, true),
        (Some(true), &without, true),
        (Some(false), &with_blocks, false),
    ] {
        for server in ["ls", "plugin:demo"] {
            let (mut editor, id) = editor("a\n", choice);
            publish(
                &mut editor,
                id,
                server,
                &[(DiagnosticSeverity::Error, "bad")],
            );
            let grid = draw_with(&mut editor, 30, theme);
            let row = u16::from(server != "ls");
            assert_eq!(
                !filled(&grid, row, fill).is_empty(),
                shown,
                "{choice:?} {server}"
            );
        }
    }
}
