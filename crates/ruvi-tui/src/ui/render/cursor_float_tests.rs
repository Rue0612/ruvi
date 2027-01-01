//! Tests of the float at the cursor.

use super::*;
use crate::ui::grid::CellGrapheme;
use ruvi_core::diagnostics::DiagnosticSeverity;

fn float(title: &str, lines: &[(FloatInk, &str)], selected: Option<usize>) -> CursorFloatSnapshot {
    CursorFloatSnapshot {
        title: title.into(),
        lines: lines.iter().map(|&(i, l)| (i, l.to_owned())).collect(),
        selected,
        scroll_offset: 0,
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
    // The bar has the color of the error, and the text one that can be read.
    assert_eq!(head.fg, theme.float_fg);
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
    // Narrow float falls back to range without key hint.
    assert!(!grid.row_text(7).contains("C-d/C-u"));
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
fn non_selectable_float_scrolls_and_updates_bottom_indicator() {
    let mut snap = CursorFloatSnapshot {
        title: "Hunk 1 of 1".into(),
        lines: (0..12)
            .map(|i| {
                let ink = if i < 6 {
                    FloatInk::Removed
                } else {
                    FloatInk::Added
                };
                let prefix = if i < 6 { '-' } else { '+' };
                (ink, format!("{prefix}change line number {i:02}"))
            })
            .collect(),
        selected: None,
        scroll_offset: 0,
        spans: Vec::new(),
    };

    // At cursor row 1 on a 40x10 terminal: below = 6 rows (1 title + 4 content + 1 indicator).
    let layout = cursor_float_layout(&snap, (1, 2), (40, 10)).unwrap();
    assert!(layout.overflows());
    assert_eq!(layout.max_lines, 4);
    assert_eq!(layout.total_lines, 12);
    assert_eq!(layout.max_scroll_offset(), 8);
    assert!(layout.contains(layout.col, layout.top));
    assert!(!layout.contains(layout.col.saturating_sub(1), layout.top));

    let grid = draw(&snap, (1, 2), (40, 10));
    let top_view = grid_text(&grid);
    assert!(top_view.contains("-change line number 00"), "{top_view}");
    assert!(!top_view.contains("+change line number 06"), "{top_view}");
    assert!(
        grid.row_text(7).contains("1\u{2013}4 of 12 · C-d/C-u"),
        "{}",
        grid.row_text(7)
    );

    // Scroll down to reveal added lines.
    snap.scroll_offset = 6;
    let grid = draw(&snap, (1, 2), (40, 10));
    let mid_view = grid_text(&grid);
    assert!(mid_view.contains("+change line number 06"), "{mid_view}");
    assert!(mid_view.contains("+change line number 09"), "{mid_view}");
    assert!(
        grid.row_text(7).contains("7\u{2013}10 of 12 · C-d/C-u"),
        "{}",
        grid.row_text(7)
    );

    // Out-of-bounds scroll_offset clamps to max_scroll_offset without blank rows.
    snap.scroll_offset = 99;
    let grid = draw(&snap, (1, 2), (40, 10));
    let bottom_view = grid_text(&grid);
    assert!(
        bottom_view.contains("+change line number 08"),
        "{bottom_view}"
    );
    assert!(
        bottom_view.contains("+change line number 11"),
        "{bottom_view}"
    );
    assert!(
        grid.row_text(7).contains("9\u{2013}12 of 12 · C-d/C-u"),
        "{}",
        grid.row_text(7)
    );
}

#[test]
fn resizing_wider_rewraps_and_clamps_scroll_offset_without_blank_rows() {
    let snap = CursorFloatSnapshot {
        title: "Hover".into(),
        lines: vec![
            (FloatInk::Plain, "a".repeat(60)),
            (FloatInk::Plain, "b".repeat(60)),
            (FloatInk::Plain, "c".repeat(60)),
        ],
        selected: None,
        scroll_offset: 10,
        spans: Vec::new(),
    };

    // Narrow 24x10 terminal (room = 20) wraps each 60-char line into 3 segments (9 total).
    let narrow_layout = cursor_float_layout(&snap, (1, 0), (24, 10)).unwrap();
    assert_eq!(narrow_layout.total_lines, 9);
    assert!(narrow_layout.overflows());

    // Widening to 80x24 rewraps back to 3 lines: fits completely, no blank rows.
    let wide_layout = cursor_float_layout(&snap, (1, 0), (80, 24)).unwrap();
    assert_eq!(wide_layout.total_lines, 3);
    assert!(!wide_layout.overflows());
    assert_eq!(wide_layout.max_scroll_offset(), 0);

    let wide_grid = draw(&snap, (1, 0), (80, 24));
    assert!(wide_grid.row_text(3).contains("aaa"));
    assert!(wide_grid.row_text(4).contains("bbb"));
    assert!(wide_grid.row_text(5).contains("ccc"));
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

/// The row of `grid` where `text` starts.
fn row_of(grid: &CellGrid, text: &str) -> Option<u16> {
    (0..grid.height()).find(|&row| grid.row_text(row).contains(text))
}

fn draw_signature(cursor: (u16, u16), other: Option<Side>, size: (u16, u16)) -> CellGrid {
    let mut grid = CellGrid::new(size.0, size.1);
    let signature = float("", &[(FloatInk::Plain, "fn f(a: u8)")], None);
    render_signature(&signature, cursor, other, &mut grid, &UiTheme::default());
    grid
}

#[test]
fn a_signature_is_above_the_cursor_or_below_it_on_the_first_row() {
    let above = draw_signature((5, 2), None, (40, 12));
    assert_eq!(row_of(&above, "fn f("), Some(4));
    let first_row = draw_signature((0, 2), None, (40, 12));
    assert_eq!(row_of(&first_row, "fn f("), Some(1));
}

#[test]
fn a_signature_never_covers_the_menu() {
    let menu = float("", &[(FloatInk::Plain, "alpha")], Some(0));
    let theme = UiTheme::default();
    // The menu is below the cursor when there is room, above it otherwise.
    for (cursor, side) in [((5, 2), Side::Below), ((8, 2), Side::Above)] {
        let lines = vec![menu.lines[0].clone(); 4];
        let menu = CursorFloatSnapshot {
            lines,
            ..menu.clone()
        };
        let mut grid = CellGrid::new(40, 12);
        assert_eq!(
            render_cursor_float(&menu, cursor, &mut grid, &theme),
            Some(side)
        );
        let other = draw_signature(cursor, Some(side), (40, 12));
        let row = row_of(&other, "fn f(").unwrap();
        assert_eq!(row < cursor.0, side == Side::Below);
    }
    // No row is left above the first one, where the menu is below.
    let grid = draw_signature((0, 2), Some(Side::Below), (40, 12));
    assert_eq!(row_of(&grid, "fn f("), None);
}

#[test]
fn a_theme_picks_the_color_of_found_letters() {
    use ruvi_core::editor::{FloatSpan, FloatStyle};

    let purple = Color::Rgb(0x9A, 0x01, 0xA7);
    let mut theme = UiTheme::default();
    theme.boxes.match_fg = Some(purple);
    let mut list = float("", &[(FloatInk::Plain, "alpha")], None);
    list.spans = vec![FloatSpan {
        line: 0,
        bytes: 0..1,
        style: FloatStyle::Match,
    }];
    let mut grid = CellGrid::new(40, 12);
    render_cursor_float(&list, (1, 2), &mut grid, &theme);
    assert_eq!(grid.get(2, 4).unwrap().fg, purple);
    assert_eq!(grid.get(2, 5).unwrap().fg, theme.float_fg);
}

#[test]
fn folder_icon_uses_file_icons_folder_with_statusline_fallback() {
    use ruvi_core::editor::{FloatSpan, FloatStyle};

    let folder_color = Color::Rgb(0x00, 0x00, 0x00);
    let mut theme = UiTheme::default();
    theme.file_icons.folder = Some(folder_color);
    let mut list = float("", &[(FloatInk::Plain, "D src")], None);
    list.spans = vec![FloatSpan {
        line: 0,
        bytes: 0..1,
        style: FloatStyle::FolderIcon,
    }];
    let mut grid = CellGrid::new(40, 12);
    render_cursor_float(&list, (1, 2), &mut grid, &theme);
    assert_eq!(grid.get(2, 4).unwrap().fg, folder_color);

    theme.file_icons.folder = None;
    let mut fallback_grid = CellGrid::new(40, 12);
    render_cursor_float(&list, (1, 2), &mut fallback_grid, &theme);
    assert_eq!(
        fallback_grid.get(2, 4).unwrap().fg,
        theme.statusline_mode_bg
    );
}
