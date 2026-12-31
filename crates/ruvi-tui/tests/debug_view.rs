#![forbid(unsafe_code)]
//! The debugger's screen (`:help debug`).

use std::path::PathBuf;

use ruvi_core::breakpoints::Breakpoint;
use ruvi_core::debug_view::{DebugInk, DebugLine, DebugStop, DebugView, OutputKind, OutputLine};
use ruvi_core::editor::{CmdlineSnapshot, EditorState, WindowOptions};
use ruvi_core::layout::SplitAxis;
use ruvi_tui::ui::{
    BlockRow, CellGrid, CellModifiers, Color, CursorShape, UiTheme, draw_debug_line, gutter_width,
    render_snapshot_to_grid,
};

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
    draw_with_theme(editor, &UiTheme::default())
}

fn draw_with_theme(editor: &mut EditorState, theme: &UiTheme) -> CellGrid {
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let snapshot = editor.render_snapshot("NORMAL", None, None);
    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, theme);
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
fn hardware_cursor_tracks_panel_row_and_output_pane_and_yields_to_cmdline() {
    let mut editor = stopped();
    let mut view = editor.debug_view().unwrap().clone();
    view.selected = Some(1);
    editor.set_debug_view(Some(view));
    let grid = draw(&mut editor);
    let areas = editor.shown_debug_areas();
    let panel = areas.panel.unwrap();
    assert_eq!(grid.cursor_pos(), Some((panel.row + 1, panel.col)));
    assert_eq!(grid.cursor_shape(), CursorShape::Block);

    // Output focus moves the cursor into the output pane and shows header cues.
    let mut view = editor.debug_view().unwrap().clone();
    view.selected = None;
    view.output_focused = true;
    view.output_scroll_up = 12;
    editor.set_debug_view(Some(view));
    let grid = draw(&mut editor);
    let output = editor.shown_debug_areas().output.unwrap();
    assert_eq!(grid.cursor_pos(), Some((output.row, output.col + 1)));
    assert_eq!(grid.cursor_shape(), CursorShape::Block);
    let header = grid.row_text(output.row);
    assert!(header.contains("▸ Output [focused] (+12)"), "{header}");
    assert!(
        grid.get(output.row, output.col + 2)
            .unwrap()
            .modifiers
            .contains(CellModifiers::MARKED)
    );

    // Command line input takes cursor priority over the focused debugger pane.
    let cmd = CmdlineSnapshot {
        prompt: ':',
        text: "help".to_owned(),
        cursor_byte: 4,
        completion: None,
    };
    let snapshot = editor.render_snapshot("COMMAND", Some(cmd), None);
    let mut cmd_grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut cmd_grid, &UiTheme::default());
    assert_eq!(cmd_grid.cursor_pos(), Some((ROWS - 1, 5)));
    assert_eq!(cmd_grid.cursor_shape(), CursorShape::Bar);
}

#[test]
fn selected_debug_row_marks_padding_left_and_right_under_custom_theme() {
    let mut editor = stopped();
    let mut view = editor.debug_view().unwrap().clone();
    view.selected = Some(1);
    editor.set_debug_view(Some(view));
    editor.sync_visible_viewports(COLS, ROWS, gutter_width);
    let snapshot = editor.render_snapshot("NORMAL", None, None);

    let theme = UiTheme {
        visual_bg: Color::Rgb(10, 20, 30),
        dialog_selected_bg: Color::Rgb(80, 90, 100),
        ..UiTheme::default()
    };
    assert_ne!(theme.visual_bg, theme.dialog_selected_bg);

    let mut grid = CellGrid::new(COLS, ROWS);
    render_snapshot_to_grid(&snapshot, &mut grid, &theme);
    let panel = editor.shown_debug_areas().panel.unwrap();
    let row = panel.row + 1;
    let row_text = grid.row_text(row);
    assert!(row_text.starts_with(" add "), "{row_text}");
    assert!(row_text.contains("f.rs:2"), "{row_text}");

    // Every cell of the selected row up to the divider (left, padding, right)
    // must carry CellModifiers::MARKED for NO_COLOR legibility.
    for col in panel.col..panel.col + panel.width - 1 {
        let cell = grid.get(row, col).unwrap();
        assert!(
            cell.modifiers.contains(CellModifiers::MARKED),
            "col {col} ({:?}) missing MARKED in {row_text:?}",
            cell.grapheme
        );
    }

    // Direct draw_debug_line call with explicit selected=true also marks left and right.
    let line = DebugLine {
        pieces: vec![(DebugInk::Plain, "x = 1".to_owned())],
        right: "i32".to_owned(),
        current: false,
    };
    let mut direct = CellGrid::new(30, 1);
    draw_debug_line(
        &line,
        (0, 0, 30),
        BlockRow::plain(theme.visual_bg),
        true,
        &mut direct,
        &theme,
    );
    assert!(
        direct
            .get(0, 0)
            .unwrap()
            .modifiers
            .contains(CellModifiers::MARKED)
    );
    let right_col = direct.row_text(0).find("i32").unwrap();
    assert!(
        direct
            .get(0, u16::try_from(right_col).unwrap())
            .unwrap()
            .modifiers
            .contains(CellModifiers::MARKED)
    );
}

#[test]
fn inline_values_preserve_modifiers_and_add_no_color_delimiter() {
    let mut editor = stopped();
    let theme = UiTheme::default();
    let grid = draw_with_theme(&mut editor, &theme);
    let row0 = grid.row_text(0);

    let unchanged_col = u16::try_from(row0.find("a = 3, ").unwrap()).unwrap();
    let unchanged = grid.get(0, unchanged_col).unwrap();
    assert_eq!(unchanged.fg, theme.debug.faint);
    assert_eq!(
        unchanged.modifiers,
        CellModifiers::ITALIC | CellModifiers::MARKED_SUBTLE
    );

    let changed_col = u16::try_from(row0.find("b = 4").unwrap()).unwrap();
    let changed = grid.get(0, changed_col).unwrap();
    assert_eq!(changed.fg, theme.debug.changed);
    assert_eq!(
        changed.modifiers,
        CellModifiers::BOLD | CellModifiers::ITALIC | CellModifiers::MARKED_SUBTLE
    );

    let no_color_theme = UiTheme {
        no_color: true,
        ..UiTheme::default()
    };
    let no_color_grid = draw_with_theme(&mut editor, &no_color_theme);
    let no_color_row = no_color_grid.row_text(0);
    assert!(
        no_color_row.contains("fn add() {     │  a = 3, b = 4"),
        "{no_color_row:?}"
    );
}

#[test]
fn inline_values_propagate_modifiers_to_wide_chars_and_truncation_mark() {
    let mut editor = stopped();
    let mut view = editor.debug_view().unwrap().clone();
    view.stop.as_mut().unwrap().values = [(
        0,
        vec![(
            DebugInk::Changed,
            "名 = 日本語テスト長い文字列で切り詰められる値".to_owned(),
        )],
    )]
    .into();
    editor.set_debug_view(Some(view));
    let grid = draw(&mut editor);
    let expected = CellModifiers::BOLD | CellModifiers::ITALIC | CellModifiers::MARKED_SUBTLE;

    let wide_col = (0..COLS)
        .find(|&c| {
            grid.get(0, c)
                .is_some_and(|cell| grid.resolve_grapheme(&cell.grapheme) == "名")
        })
        .expect("wide char should render");
    assert_eq!(grid.get(0, wide_col).unwrap().modifiers, expected);
    assert_eq!(grid.get(0, wide_col + 1).unwrap().modifiers, expected);

    let cut_col = (0..COLS)
        .find(|&c| {
            grid.get(0, c)
                .is_some_and(|cell| grid.resolve_grapheme(&cell.grapheme) == "\u{2026}")
        })
        .expect("truncated inline value should end with ellipsis");
    assert_eq!(grid.get(0, cut_col).unwrap().modifiers, expected);
}

#[test]
fn panel_selection_and_faint_text_use_debug_theme_and_non_color_markers() {
    let mut editor = stopped();
    let mut view = editor.debug_view().unwrap().clone();
    view.selected = Some(1);
    view.output.push(OutputLine {
        kind: OutputKind::Build,
        text: "compiling".to_owned(),
    });
    editor.set_debug_view(Some(view));

    let theme = UiTheme::default();
    let grid = draw_with_theme(&mut editor, &theme);
    let row1 = grid.row_text(1);

    let name_col = u16::try_from(row1.find("add").unwrap()).unwrap();
    let name_cell = grid.get(1, name_col).unwrap();
    assert_eq!(name_cell.bg, theme.visual_bg);
    assert!(
        name_cell
            .modifiers
            .contains(CellModifiers::BOLD | CellModifiers::MARKED)
    );

    let right_col = u16::try_from(row1.find("f.rs:2").unwrap()).unwrap();
    let right_cell = grid.get(1, right_col).unwrap();
    assert_eq!(right_cell.fg, theme.debug.faint);
    assert_eq!(right_cell.bg, theme.visual_bg);
    assert!(
        right_cell
            .modifiers
            .contains(CellModifiers::BOLD | CellModifiers::MARKED)
    );

    let build_row = (0..ROWS)
        .find(|&r| grid.row_text(r).contains("compiling"))
        .expect("build output row should render");
    let build_col = u16::try_from(grid.row_text(build_row).find("compiling").unwrap()).unwrap();
    assert_eq!(
        grid.get(build_row, build_col).unwrap().fg,
        theme.debug.faint
    );

    let hint_cell = grid.get(ROWS - 1, 0).unwrap();
    assert_eq!(hint_cell.fg, theme.debug.faint);
}
