use super::*;
use crate::ui::selection::SELECTION_GLYPH;
use ruvi_core::diagnostics::DiagnosticSeverity;

fn completion_float(selected: Option<usize>) -> CursorFloatSnapshot {
    CursorFloatSnapshot {
        title: "Completion".into(),
        lines: vec![
            (FloatInk::Plain, "alpha".into()),
            (FloatInk::Plain, "beta".into()),
        ],
        selected,
        scroll_offset: 0,
    }
}

#[test]
fn selectable_completion_menu_renders_marker_and_bold_text() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(40, 12);
    render_cursor_float(&completion_float(Some(1)), (1, 2), &mut grid, &theme);

    // Row 2 is box top border, row 3 is "alpha" (unselected), row 4 is "beta" (selected).
    let row_unsel = grid.row_text(3);
    let row_sel = grid.row_text(4);
    assert!(row_unsel.contains("│  alpha"), "{row_unsel:?}");
    assert!(row_sel.contains("│❯ beta"), "{row_sel:?}");

    let marker_cell = grid.get(4, 3).unwrap();
    assert_eq!(
        grid.resolve_grapheme(&marker_cell.grapheme),
        SELECTION_GLYPH
    );
    assert_eq!(marker_cell.fg, theme.dialog_key_fg);
    assert_eq!(marker_cell.bg, theme.dialog_selected_bg);
    assert!(marker_cell.modifiers.contains(CellModifiers::BOLD));

    let text_cell = grid.get(4, 5).unwrap();
    assert_eq!(grid.resolve_grapheme(&text_cell.grapheme), "b");
    assert!(text_cell.modifiers.contains(CellModifiers::BOLD));

    let unsel_text = grid.get(3, 5).unwrap();
    assert_eq!(grid.resolve_grapheme(&unsel_text.grapheme), "a");
    assert_eq!(unsel_text.modifiers, CellModifiers::NONE);
}

#[test]
fn non_selectable_hover_float_omits_marker_gutter() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(40, 12);
    render_cursor_float(&completion_float(None), (1, 2), &mut grid, &theme);

    let row0 = grid.row_text(3);
    let row1 = grid.row_text(4);
    assert!(row0.contains("│alpha"), "{row0:?}");
    assert!(row1.contains("│beta"), "{row1:?}");
    assert!(!row0.contains(SELECTION_GLYPH));
    assert!(!row1.contains(SELECTION_GLYPH));
}

#[test]
fn the_lines_of_a_change_have_the_colors_of_a_diff() {
    let theme = UiTheme::default();
    let mut float = completion_float(None);
    float.lines[0] = (FloatInk::Removed, "-old".into());
    float.lines[1] = (FloatInk::Added, "+new".into());
    let mut grid = CellGrid::new(40, 12);
    render_cursor_float(&float, (1, 2), &mut grid, &theme);
    assert!(grid.row_text(3).contains("│-old "));
    // The whole row, past the end of the text too.
    for col in [3, 10] {
        assert_eq!(grid.get(3, col).unwrap().bg, theme.diff.delete_bg);
        assert_eq!(grid.get(4, col).unwrap().bg, theme.diff.add_bg);
    }
}

#[test]
fn narrow_terminals_do_not_panic() {
    let theme = UiTheme::default();
    for (w, h) in [(5, 5), (8, 6), (12, 8), (19, 10)] {
        let mut grid = CellGrid::new(w, h);
        render_cursor_float(&completion_float(Some(0)), (1, 0), &mut grid, &theme);
    }
}

fn grid_text(grid: &CellGrid) -> String {
    (0..grid.height())
        .map(|r| grid.row_text(r))
        .collect::<Vec<_>>()
        .join("\n")
}

fn ten_item_completion(selected: Option<usize>) -> CursorFloatSnapshot {
    CursorFloatSnapshot {
        title: "Completion".into(),
        lines: (0..10)
            .map(|i| (FloatInk::Plain, format!("item_{i}")))
            .collect(),
        selected,
        scroll_offset: 0,
    }
}

#[test]
fn scrolls_selected_item_into_view_on_80x24_at_cursor_row_10_and_11() {
    let theme = UiTheme::default();
    for cursor_row in [10u16, 11u16] {
        let mut grid = CellGrid::new(80, 24);
        render_cursor_float(
            &ten_item_completion(Some(9)),
            (cursor_row, 4),
            &mut grid,
            &theme,
        );
        let joined = grid_text(&grid);
        assert!(joined.contains("│❯ item_9"), "row={cursor_row}:\n{joined}");
        assert!(!joined.contains("item_0"), "row={cursor_row}:\n{joined}");
        assert!(joined.contains("10/10"), "row={cursor_row}:\n{joined}");
        assert_eq!(grid.row_text(22).trim(), "");
        assert_eq!(grid.row_text(23).trim(), "");
    }
}

#[test]
fn out_of_bounds_selection_clamps_window_without_emptying_float() {
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(80, 24);
    render_cursor_float(&ten_item_completion(Some(99)), (10, 4), &mut grid, &theme);
    let joined = grid_text(&grid);
    assert!(joined.contains("item_9"), "{joined}");
    assert!(joined.contains("2-10/10"), "{joined}");
}

#[test]
fn wraps_non_selectable_float_and_caps_above_status_bar() {
    let theme = UiTheme::default();
    let float = CursorFloatSnapshot {
        title: "Hover".into(),
        lines: vec![(
            FloatInk::Severity(DiagnosticSeverity::Warn),
            "abcdefghijklmnopqrstuvwxyz".into(),
        )],
        selected: None,
        scroll_offset: 0,
    };
    let mut grid = CellGrid::new(12, 10);
    render_cursor_float(&float, (1, 0), &mut grid, &theme);
    assert!(grid.row_text(3).contains("│abcdefghij│"));
    assert!(grid.row_text(4).contains("│klmnopqrst│"));
    assert!(grid.row_text(5).contains("│uvwxyz"));

    let tall = CursorFloatSnapshot {
        title: "Diagnostics".into(),
        lines: vec![(
            FloatInk::Severity(DiagnosticSeverity::Error),
            "a".repeat(120),
        )],
        selected: None,
        scroll_offset: 0,
    };
    let mut short_grid = CellGrid::new(14, 10);
    render_cursor_float(&tall, (1, 0), &mut short_grid, &theme);
    assert_eq!(short_grid.row_text(8).trim(), "");
    assert_eq!(short_grid.row_text(9).trim(), "");
    assert!(short_grid.row_text(7).contains("1-4/10"));
    // Narrow float falls back to range without key hint.
    assert!(!short_grid.row_text(7).contains("C-d/C-u"));
}

#[test]
fn selectable_truncation_draws_ellipsis_and_preserves_marker_and_wide_chars() {
    let theme = UiTheme::default();
    let wide_float = CursorFloatSnapshot {
        title: "Completion".into(),
        lines: vec![
            (FloatInk::Plain, "very_long_completion_item".into()),
            (FloatInk::Plain, "漢漢漢漢漢".into()),
        ],
        selected: Some(0),
        scroll_offset: 0,
    };
    let mut grid = CellGrid::new(12, 10);
    render_cursor_float(&wide_float, (1, 0), &mut grid, &theme);
    assert!(grid.row_text(3).contains("│❯ very_lo…│"));
    assert!(grid.row_text(4).contains("│  漢漢漢…"));

    let mut narrow = CellGrid::new(5, 8);
    render_cursor_float(&wide_float, (1, 0), &mut narrow, &theme);
    assert_eq!(
        narrow.resolve_grapheme(&narrow.get(3, 1).unwrap().grapheme),
        SELECTION_GLYPH
    );
    assert_eq!(
        narrow.resolve_grapheme(&narrow.get(3, 3).unwrap().grapheme),
        ELLIPSIS
    );

    let mut tiny = CellGrid::new(5, 5);
    draw_float_line(
        &mut tiny,
        (0, 0),
        SELECTION_MARKER_WIDTH,
        "alpha",
        (FloatInk::Plain, true, true),
        &theme,
    );
    assert_eq!(
        tiny.resolve_grapheme(&tiny.get(0, 0).unwrap().grapheme),
        SELECTION_GLYPH
    );
    assert_eq!(
        tiny.resolve_grapheme(&tiny.get(0, 1).unwrap().grapheme),
        " "
    );
}

#[test]
fn non_selectable_float_scrolls_and_updates_bottom_border_hint() {
    let theme = UiTheme::default();
    let mut float = CursorFloatSnapshot {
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
    };

    // At cursor row 1 on a 40x10 terminal: below = 6 rows -> 4 visible content lines.
    let layout = cursor_float_layout(&float, (1, 2), (40, 10)).unwrap();
    assert!(layout.overflows());
    assert_eq!(layout.max_lines, 4);
    assert_eq!(layout.total_lines, 12);
    assert_eq!(layout.max_scroll_offset(), 8);
    assert!(layout.contains(layout.col, layout.top));
    assert!(!layout.contains(layout.col.saturating_sub(1), layout.top));

    let mut grid = CellGrid::new(40, 10);
    render_cursor_float(&float, (1, 2), &mut grid, &theme);
    let top_view = grid_text(&grid);
    assert!(top_view.contains("-change line number 00"), "{top_view}");
    assert!(!top_view.contains("+change line number 06"), "{top_view}");
    assert!(
        grid.row_text(7).contains("1-4/12 · C-d/C-u"),
        "{}",
        grid.row_text(7)
    );

    // Scroll down to reveal added lines.
    float.scroll_offset = 6;
    let mut grid = CellGrid::new(40, 10);
    render_cursor_float(&float, (1, 2), &mut grid, &theme);
    let mid_view = grid_text(&grid);
    assert!(mid_view.contains("+change line number 06"), "{mid_view}");
    assert!(mid_view.contains("+change line number 09"), "{mid_view}");
    assert!(
        grid.row_text(7).contains("7-10/12 · C-d/C-u"),
        "{}",
        grid.row_text(7)
    );

    // Out-of-bounds scroll_offset clamps to max_scroll_offset without blank rows.
    float.scroll_offset = 99;
    let mut grid = CellGrid::new(40, 10);
    render_cursor_float(&float, (1, 2), &mut grid, &theme);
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
        grid.row_text(7).contains("9-12/12 · C-d/C-u"),
        "{}",
        grid.row_text(7)
    );
}

#[test]
fn resizing_wider_rewraps_and_clamps_scroll_offset_without_blank_rows() {
    let theme = UiTheme::default();
    let float = CursorFloatSnapshot {
        title: "Hover".into(),
        lines: vec![
            (FloatInk::Plain, "a".repeat(60)),
            (FloatInk::Plain, "b".repeat(60)),
            (FloatInk::Plain, "c".repeat(60)),
        ],
        selected: None,
        scroll_offset: 10,
    };

    // Narrow 22x10 terminal wraps each 60-char line into 3 segments (9 total).
    let narrow_layout = cursor_float_layout(&float, (1, 0), (22, 10)).unwrap();
    assert_eq!(narrow_layout.total_lines, 9);
    assert!(narrow_layout.overflows());

    // Widening to 80x24 rewraps back to 3 lines: fits completely, no blank rows.
    let wide_layout = cursor_float_layout(&float, (1, 0), (80, 24)).unwrap();
    assert_eq!(wide_layout.total_lines, 3);
    assert!(!wide_layout.overflows());
    assert_eq!(wide_layout.max_scroll_offset(), 0);

    let mut wide_grid = CellGrid::new(80, 24);
    render_cursor_float(&float, (1, 0), &mut wide_grid, &theme);
    assert!(wide_grid.row_text(3).contains("aaa"));
    assert!(wide_grid.row_text(4).contains("bbb"));
    assert!(wide_grid.row_text(5).contains("ccc"));
}
