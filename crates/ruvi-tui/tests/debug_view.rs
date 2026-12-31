#![forbid(unsafe_code)]
//! The debugger's screen (`:help debug`).

use std::path::PathBuf;

use ruvi_core::breakpoints::Breakpoint;
use ruvi_core::debug_view::{
    DebugInk, DebugLine, DebugStop, DebugView, OutputKind, OutputLine, OutputView,
};
use ruvi_core::editor::{EditorState, WindowOptions};
use ruvi_core::layout::SplitAxis;
use ruvi_tui::ui::{CellGrid, UiTheme, gutter_width, render_snapshot_to_grid};

const COLS: u16 = 80;
const ROWS: u16 = 24;

fn stopped() -> EditorState {
    let mut editor = EditorState::new();
    editor.set_window_options(WindowOptions {
        signcolumn: true,
        number: true,
        ..WindowOptions::default()
    });
    let path = PathBuf::from("/nowhere/f.rs");
    let id = editor.open_text("fn add() {\n    sum\n}\n", Some(path.clone()));
    editor.set_breakpoint(id, 1, Some(Breakpoint::default()));
    let value = DebugLine {
        pieces: vec![
            (DebugInk::Plain, "   a = ".to_owned()),
            (DebugInk::Value, "3".to_owned()),
        ],
        ..DebugLine::default()
    };
    let call = DebugLine {
        pieces: vec![(DebugInk::Plain, " add".to_owned())],
        right: "f.rs:2".to_owned(),
        current: true,
    };
    let output = [
        (OutputKind::Debugger, "log i=2"),
        (OutputKind::Program, "total 3"),
    ];
    editor.set_debug_view(Some(DebugView {
        panel: Some(vec![value, call]),
        output: output
            .map(|(kind, text)| OutputLine {
                kind,
                text: text.to_owned(),
            })
            .into(),
        stop: Some(DebugStop {
            path,
            row: 1,
            values: [(
                0,
                vec![
                    (DebugInk::Faint, "a = 3, ".to_owned()),
                    (DebugInk::Changed, "b = 4".to_owned()),
                ],
            )]
            .into(),
            problem: None,
        }),
        status: "Stopped at line 2".to_owned(),
        hints: "F5 go on".to_owned(),
        ..DebugView::default()
    }));
    editor
}

fn draw(editor: &mut EditorState) -> CellGrid {
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, &UiTheme::default());
    grid
}

fn rows(grid: &CellGrid) -> Vec<String> {
    (0..ROWS).map(|row| grid.row_text(row)).collect()
}

#[test]
fn the_stop_shows_in_the_code_the_panel_the_output_and_the_statusline() {
    let grid = draw(&mut stopped());
    let text = rows(&grid);
    let theme = UiTheme::default();
    assert!(text[0].starts_with("   a = 3 "), "{text:#?}");
    assert!(text[0].contains("fn add() {    a = 3, b = 4"), "{text:#?}");
    let changed = text[0].chars().position(|c| c == 'b').unwrap();
    let changed = grid.get(0, u16::try_from(changed).unwrap()).unwrap();
    assert_eq!(changed.fg, theme.debug.changed);
    assert!(text[1].starts_with(" add "), "{text:#?}");
    assert!(text[1].contains(" f.rs:2 │▶"), "{text:#?}");

    let sign = text[1].chars().position(|c| c == '▶').unwrap();
    let sign = grid.get(1, u16::try_from(sign).unwrap()).unwrap();
    assert_eq!(sign.fg, theme.debug.stopped_fg);
    assert_eq!(sign.bg, theme.debug.stopped_bg);
    assert_eq!(grid.get(1, COLS - 1).unwrap().bg, theme.debug.stopped_bg);

    let title = text
        .iter()
        .position(|row| row.contains(" Output "))
        .unwrap();
    assert!(text[title + 1].contains("│ log i=2"), "{text:#?}");
    assert!(text[title + 2].contains("│ total 3"), "{text:#?}");

    let status = &text[usize::from(ROWS) - 2];
    assert!(status.trim_start().starts_with("NORMAL"), "{status}");
    assert!(status.contains("f.rs Stopped at line 2"), "{status}");
    assert!(status.trim_end().ends_with("Debug"), "{status}");
    assert!(text[usize::from(ROWS) - 1].starts_with("F5 go on"));
}

#[test]
fn each_window_of_a_split_keeps_its_statusline() {
    let mut editor = stopped();
    let _ = editor.split_active(SplitAxis::Horizontal, true);
    let text = rows(&draw(&mut editor));
    let named = text.iter().filter(|row| row.contains("f.rs ")).count();
    assert_eq!(named, 2, "{text:#?}");
    let debug = text.iter().filter(|row| row.contains(" Debug")).count();
    assert_eq!(debug, 1, "{text:#?}");
}

#[test]
fn a_problem_shows_under_its_line_in_the_color_of_errors() {
    let mut editor = stopped();
    let mut view = editor.debug_view().unwrap().clone();
    let problem = "panic: attempt to add with overflow\nleft: 1".to_owned();
    view.stop.as_mut().unwrap().problem = Some(problem);
    editor.set_debug_view(Some(view));
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    editor.sync_diagnostic_lines();
    let grid = draw(&mut editor);
    let text = rows(&grid);
    assert!(text[1].contains("    sum"), "{text:#?}");
    let message = "    ╰─ panic: attempt to add with overflow";
    assert!(text[2].contains(message), "{text:#?}");
    assert!(text[3].contains("       left: 1"), "{text:#?}");
    let error = UiTheme::default().diagnostic_error_fg;
    for (row, ch) in [(1, '▶'), (2, '╰'), (ROWS - 2, 'S')] {
        let row_text = &text[usize::from(row)];
        let at = if ch == 'S' {
            let before = row_text.split("Stopped at").next().unwrap();
            before.chars().count()
        } else {
            row_text.chars().position(|c| c == ch).unwrap()
        };
        let cell = grid.get(row, u16::try_from(at).unwrap()).unwrap();
        assert_eq!(cell.fg, error, "{ch}");
    }
}

#[test]
fn focused_output_highlights_header_shows_scroll_indicator_and_wraps_long_lines() {
    let mut editor = stopped();
    let mut view = editor.debug_view().unwrap().clone();
    let long_error = "error[E0308]: mismatched types in src/very/long/path/module.rs:42:9 expected `usize`, found `&str` 日本語テスト";
    view.output = vec![OutputLine {
        kind: OutputKind::Error,
        text: long_error.to_owned(),
    }];
    view.output_view = OutputView {
        focused: true,
        wrap: true,
        horizontal_offset: 0,
        total_lines: 25,
        hidden_above: 12,
        hidden_below: 4,
    };
    editor.set_debug_view(Some(view));

    let grid = draw(&mut editor);
    let text = rows(&grid);
    let theme = UiTheme::default();
    let title_row = text
        .iter()
        .position(|row| row.contains(" Output "))
        .unwrap();

    // Focused title uses highlighted badge background and shows scroll counts.
    let title_col = text[title_row].find(" Output ").unwrap();
    let title_cell = grid
        .get(
            u16::try_from(title_row).unwrap(),
            u16::try_from(title_col + 1).unwrap(),
        )
        .unwrap();
    assert_eq!(title_cell.fg, theme.statusline_mode_fg);
    assert_eq!(title_cell.bg, theme.float_border_fg);
    assert!(
        text[title_row].contains("↑12 ↓4"),
        "expected scroll indicator in header: {}",
        text[title_row]
    );

    // Long line wraps across multiple visual rows without losing trailing text.
    let output_body: String = text[title_row + 1..usize::from(ROWS) - 2]
        .iter()
        .map(|row| {
            row.split_once('│')
                .map_or(row.as_str(), |(_, right)| right)
                .trim()
        })
        .collect::<Vec<_>>()
        .join("");
    assert!(
        output_body.contains("error[E0308]: mismatched types"),
        "{text:#?}"
    );
    assert!(output_body.contains("found `&str`"), "{text:#?}");
    assert!(output_body.contains("日本語テスト"), "{text:#?}");
}

#[test]
fn unwrapped_output_scrolls_horizontally_and_shows_nowrap_indicator() {
    let mut editor = stopped();
    let mut view = editor.debug_view().unwrap().clone();
    view.output = vec![OutputLine {
        kind: OutputKind::Program,
        text: "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ".to_owned(),
    }];
    view.output_view = OutputView {
        focused: true,
        wrap: false,
        horizontal_offset: 10,
        total_lines: 1,
        hidden_above: 0,
        hidden_below: 0,
    };
    editor.set_debug_view(Some(view));

    let grid = draw(&mut editor);
    let text = rows(&grid);
    let title_row = text
        .iter()
        .position(|row| row.contains(" Output "))
        .unwrap();
    assert!(
        text[title_row].contains("nowrap +10"),
        "expected nowrap indicator: {}",
        text[title_row]
    );
    assert!(
        text[title_row + 1].contains("│ abcdefghij"),
        "expected horizontal offset slice: {}",
        text[title_row + 1]
    );
    assert!(
        !text[title_row + 1].contains("0123456789"),
        "prefix should be scrolled off left edge: {}",
        text[title_row + 1]
    );
}
