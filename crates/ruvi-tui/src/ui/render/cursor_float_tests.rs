//! Tests of the float at the cursor.

use super::*;
use crate::ui::grid::CellGrapheme;
use ruvi_core::diagnostics::DiagnosticSeverity;

fn float(title: &str, lines: &[(FloatInk, &str)], selected: Option<usize>) -> CursorFloatSnapshot {
    CursorFloatSnapshot {
        title: title.into(),
        lines: lines.iter().map(|&(i, l)| (i, l.to_owned())).collect(),
        selected,
        spans: Vec::new(),
    }
}

fn draw(float: &CursorFloatSnapshot, cursor: (u16, u16), size: (u16, u16)) -> CellGrid {
    let mut grid = CellGrid::new(size.0, size.1);
    render_cursor_float(float, cursor, &mut grid, &UiTheme::default());
    grid
}

fn grid_text(grid: &CellGrid) -> String {
    (0..grid.height())
        .map(|r| grid.row_text(r))
        .collect::<Vec<_>>()
        .join("\n")
}

fn problem(severity: DiagnosticSeverity, head: bool) -> FloatInk {
    FloatInk::Diagnostic { severity, head }
}

#[test]
fn a_diagnostic_box_is_a_bar_and_the_message_with_its_first_line_bold() {
    let theme = UiTheme::default();
    let error = DiagnosticSeverity::Error;
    let warn = DiagnosticSeverity::Warn;
    let lines = [
        (problem(error, true), "mismatched types"),
        (problem(error, false), "expected `&str`"),
        (FloatInk::Gap, ""),
        (problem(warn, true), "unused"),
    ];
    let grid = draw(&float("", &lines, None), (1, 2), (40, 12));
    // Right below the cursor: no title row and no border.
    assert!(grid.row_text(2).contains("\u{258e} mismatched types"));
    let head = grid.get(2, 4).unwrap();
    assert_eq!(head.fg, theme.diagnostic_error_fg);
    assert!(head.modifiers.contains(CellModifiers::BOLD));
    let body = grid.get(3, 4).unwrap();
    assert_eq!(body.fg, theme.float_fg);
    assert_eq!(body.modifiers, CellModifiers::NONE);
    assert_eq!(grid.get(3, 2).unwrap().fg, theme.diagnostic_error_fg);
    assert_eq!(grid.row_text(4).trim(), "");
    assert_eq!(grid.get(5, 2).unwrap().fg, theme.diagnostic_warn_fg);
    assert_eq!(grid.row_text(6).trim(), "");
}

#[test]
fn a_menu_marks_its_row_by_color_and_not_by_a_mark() {
    let theme = UiTheme::default();
    let lines = [(FloatInk::Plain, "alpha"), (FloatInk::Plain, "beta")];
    let grid = draw(&float("", &lines, Some(1)), (1, 2), (40, 12));
    let text = grid_text(&grid);
    assert!(!text.contains('\u{276f}') && !text.contains('>'), "{text}");
    let selected = grid.get(3, 4).unwrap();
    assert_eq!(selected.bg, theme.dialog_selected_bg);
    assert!(selected.modifiers.contains(CellModifiers::BOLD));
    assert_eq!(grid.get(2, 4).unwrap().bg, theme.block_bg());
}

#[test]
fn a_titled_float_keeps_its_title_above_the_lines() {
    let lines = [(FloatInk::Plain, "1. Import")];
    let grid = draw(&float("Code actions", &lines, Some(0)), (1, 0), (40, 12));
    assert!(grid.row_text(2).contains("\u{258e} Code actions"));
    assert!(grid.row_text(3).contains("\u{258e} 1. Import"));
}

#[test]
fn the_lines_of_a_change_have_the_colors_of_a_diff() {
    let theme = UiTheme::default();
    let lines = [(FloatInk::Removed, "-old"), (FloatInk::Added, "+new")];
    let grid = draw(&float("", &lines, None), (1, 2), (40, 12));
    assert!(grid.row_text(2).contains("-old"));
    assert_eq!(grid.get(2, 7).unwrap().bg, theme.diff.delete_bg);
    assert_eq!(grid.get(3, 7).unwrap().bg, theme.diff.add_bg);
}

#[test]
fn long_lines_wrap_at_words_and_keep_their_indentation() {
    assert_eq!(
        wrap_indented("    let value = 1;", 12),
        ["    let", "    value =", "    1;"]
    );
    assert_eq!(wrap_indented("  fits", 12), ["  fits"]);
}

#[test]
fn a_float_too_tall_says_how_much_it_shows_and_stays_above_the_status() {
    let lines: Vec<(FloatInk, &str)> = (0..10).map(|_| (FloatInk::Plain, "item")).collect();
    let grid = draw(&float("", &lines, None), (1, 0), (40, 10));
    assert!(
        grid.row_text(7).contains("1\u{2013}5 of 10"),
        "{}",
        grid_text(&grid)
    );
    assert_eq!(grid.row_text(8).trim(), "");
    let grid = draw(&float("", &lines, Some(9)), (1, 0), (40, 10));
    assert!(
        grid.row_text(7).contains("6\u{2013}10 of 10"),
        "{}",
        grid_text(&grid)
    );
}

#[test]
fn narrow_terminals_do_not_panic() {
    let lines = [(FloatInk::Plain, "\u{6f22}\u{6f22}\u{6f22}\u{6f22}")];
    for size in [(5, 5), (8, 6), (12, 8), (19, 10)] {
        let _ = draw(&float("Title", &lines, Some(0)), (1, 0), size);
        let _ = draw(&float("", &lines, None), (1, 0), size);
    }
}

#[test]
fn without_colors_the_severity_is_written() {
    let theme = UiTheme {
        no_color: true,
        ..UiTheme::default()
    };
    let ink = problem(DiagnosticSeverity::Hint, true);
    let mut grid = CellGrid::new(30, 8);
    render_cursor_float(&float("", &[(ink, "tip")], None), (1, 0), &mut grid, &theme);
    assert!(grid.row_text(2).contains("H: tip"), "{}", grid_text(&grid));
}

#[test]
fn marks_stay_on_their_letters_when_a_line_wraps() {
    let theme = UiTheme::default();
    let line = "  fn count(first_value: usize, second_value: usize)";
    let mut shown = float("", &[(FloatInk::Plain, line)], None);
    let from = line.find("second_value").unwrap();
    shown.spans = vec![FloatSpan {
        line: 0,
        bytes: from..from + "second_value: usize".len(),
        style: FloatStyle::Current,
    }];
    let grid = draw(&shown, (1, 0), (34, 12));
    let underlined: String = (0..grid.height())
        .flat_map(|row| (0..grid.width()).map(move |col| (row, col)))
        .filter_map(|(row, col)| grid.get(row, col))
        .filter(|cell| cell.modifiers.contains(CellModifiers::UNDERLINE))
        .filter_map(|cell| match &cell.grapheme {
            CellGrapheme::Inline(text) => Some(text.as_str()),
            CellGrapheme::Interned(_) => None,
        })
        .collect();
    assert_eq!(underlined, "second_value: usize", "{}", grid_text(&grid));
    assert_eq!(grid.get(2, 2).unwrap().fg, theme.float_fg);
}
