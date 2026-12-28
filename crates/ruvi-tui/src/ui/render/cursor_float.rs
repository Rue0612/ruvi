//! The float anchored at the cursor: diagnostics, hover and the completion menu.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use ruvi_core::editor::{CursorFloatSnapshot, FloatInk};

use super::UiTheme;
use super::draw_rounded_box;
use super::pane::diagnostic_fg;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::sanitize::sanitize_text;
use crate::ui::selection::{SELECTION_MARKER_WIDTH, draw_selection_marker};

/// Marks selectable completion rows cut to fit inside the float width.
const ELLIPSIS: &str = "…";

/// Draws the float anchored at the cursor: below it when it fits there,
/// above it otherwise, and shifted left to stay on screen.
pub(super) fn render_cursor_float(
    float: &CursorFloatSnapshot,
    (cursor_row, cursor_col): (u16, u16),
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    const MAX_WIDTH: usize = 80;
    let (cols, rows) = (grid.width(), grid.height());
    if cols < 5 || rows < 5 {
        return;
    }
    let selectable = float.selected.is_some();
    let marker_w = if selectable {
        SELECTION_MARKER_WIDTH
    } else {
        0
    };
    let sanitized: Vec<(FloatInk, String)> = float
        .lines
        .iter()
        .map(|(ink, l)| (*ink, sanitize_text(l).into_owned()))
        .collect();
    let max_text_width = MAX_WIDTH.min(usize::from(cols).saturating_sub(2));
    let text_width = sanitized
        .iter()
        .map(|(_, l)| UnicodeWidthStr::width(l.as_str()).saturating_add(marker_w))
        .chain(std::iter::once(
            UnicodeWidthStr::width(float.title.as_str()) + 2,
        ))
        .max()
        .unwrap_or(0)
        .min(max_text_width);
    let display_lines: Vec<(FloatInk, String)> = if selectable {
        sanitized
    } else {
        sanitized
            .into_iter()
            .flat_map(|(ink, line)| {
                wrap_line(&line, text_width)
                    .into_iter()
                    .map(move |segment| (ink, segment))
            })
            .collect()
    };
    let width = u16::try_from(text_width + 2).unwrap_or(cols);
    // Rows between the editor text and the bottom two lines (status, command).
    let below = rows.saturating_sub(cursor_row.saturating_add(3));
    let above = cursor_row;
    let wanted = u16::try_from(display_lines.len() + 2).unwrap_or(u16::MAX);
    let (top, height) = if wanted <= below || below >= above {
        (cursor_row + 1, wanted.min(below))
    } else {
        let h = wanted.min(above);
        (cursor_row - h, h)
    };
    if height < 3 {
        return;
    }
    let col = cursor_col.min(cols.saturating_sub(width));
    draw_rounded_box(
        grid,
        top,
        col,
        width,
        height,
        Some(&float.title),
        theme.float_border_fg,
        theme.float_bg,
    );
    let max_lines = usize::from(height - 2);
    let total = display_lines.len();
    let window_start = scroll_window_start(float.selected, total, max_lines);
    for (row_idx, (ink, line)) in display_lines
        .iter()
        .skip(window_start)
        .take(max_lines)
        .enumerate()
    {
        let r = top
            .saturating_add(1)
            .saturating_add(u16::try_from(row_idx).unwrap_or(0));
        let item_idx = window_start.saturating_add(row_idx);
        draw_float_line(
            grid,
            (r, col.saturating_add(1)),
            text_width,
            line,
            (*ink, selectable, float.selected == Some(item_idx)),
            theme,
        );
    }
    if total > max_lines {
        let indicator = format_scroll_indicator(float.selected, window_start, max_lines, total);
        let bottom = top.saturating_add(height - 1);
        draw_scroll_indicator(grid, bottom, col, width, &indicator, theme);
    }
}

/// Computes the first visible row index so `selected` stays inside the
/// `max_lines` viewport, clamping out-of-bounds selections to the last window.
fn scroll_window_start(selected: Option<usize>, total: usize, max_lines: usize) -> usize {
    let max_start = total.saturating_sub(max_lines);
    match selected {
        Some(sel) => sel
            .saturating_add(1)
            .saturating_sub(max_lines)
            .min(max_start),
        None => 0,
    }
}

/// Formats a compact overflow position label for the bottom border.
fn format_scroll_indicator(
    selected: Option<usize>,
    window_start: usize,
    max_lines: usize,
    total: usize,
) -> String {
    if let Some(sel) = selected
        && sel < total
    {
        format!("{}/{total}", sel + 1)
    } else {
        let start = window_start + 1;
        let end = window_start.saturating_add(max_lines).min(total);
        format!("{start}-{end}/{total}")
    }
}

/// Draws a right-aligned scroll position indicator on the float's bottom border
/// when it fits inside the horizontal border segment.
fn draw_scroll_indicator(
    grid: &mut CellGrid,
    bottom: u16,
    col: u16,
    width: u16,
    indicator: &str,
    theme: &UiTheme,
) {
    if bottom >= grid.height() || width < 4 {
        return;
    }
    let label = format!(" {indicator} ");
    let label_w = UnicodeWidthStr::width(label.as_str());
    if label_w == 0 || label_w > usize::from(width.saturating_sub(2)) {
        return;
    }
    let right = col.saturating_add(width - 1);
    let Some(label_w_u16) = u16::try_from(label_w).ok() else {
        return;
    };
    let mut cur_col = right.saturating_sub(label_w_u16);
    if cur_col <= col {
        return;
    }
    for ch in label.chars() {
        if cur_col >= right || cur_col >= grid.width() {
            break;
        }
        grid.set_cell_with_char(
            bottom,
            cur_col,
            ch,
            theme.float_border_fg,
            theme.float_bg,
            None,
            CellModifiers::NONE,
        );
        cur_col = cur_col.saturating_add(1);
    }
}

/// Wraps `line` on grapheme boundaries so each segment fits within `max_width`
/// terminal cells, preserving empty lines.
fn wrap_line(line: &str, max_width: usize) -> Vec<String> {
    if line.is_empty() || max_width == 0 {
        return vec![line.to_owned()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut cur_w = 0usize;
    for g in line.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if cur_w > 0 && cur_w.saturating_add(gw) > max_width {
            out.push(std::mem::take(&mut current));
            cur_w = 0;
        }
        current.push_str(g);
        cur_w = cur_w.saturating_add(gw);
    }
    if !current.is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

/// Paints a single row inside the cursor float, including its selection marker
/// gutter when the float is selectable and a trailing ellipsis when truncated.
fn draw_float_line(
    grid: &mut CellGrid,
    (r, start_col): (u16, u16),
    text_width: usize,
    line: &str,
    (ink, selectable, is_selected): (FloatInk, bool, bool),
    theme: &UiTheme,
) {
    let (fg, bg) = match ink {
        _ if is_selected => (theme.float_fg, theme.dialog_selected_bg),
        FloatInk::Plain => (theme.float_fg, theme.float_bg),
        FloatInk::Severity(severity) => (diagnostic_fg(severity, theme), theme.float_bg),
        FloatInk::Added => (theme.float_fg, theme.diff.add_bg),
        FloatInk::Removed => (theme.float_fg, theme.diff.delete_bg),
    };
    if bg != theme.float_bg {
        fill_row(grid, r, start_col, text_width, bg);
    }
    let marker_end = if selectable {
        draw_selection_marker(grid, r, start_col, text_width, is_selected, bg, theme)
    } else {
        0
    };
    let mods = if is_selected {
        CellModifiers::BOLD
    } else {
        CellModifiers::NONE
    };
    let avail = text_width.saturating_sub(marker_end);
    let total_w: usize = line.graphemes(true).map(UnicodeWidthStr::width).sum();
    let truncated = total_w > avail;
    let limit = if truncated {
        text_width.saturating_sub(1)
    } else {
        text_width
    };
    let mut offset = marker_end;
    for g in line.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if offset.saturating_add(gw) > limit {
            break;
        }
        let c = start_col.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        grid.set_cell(r, c, g, fg, bg, None, mods);
        if gw == 2 {
            grid.set_continuation(r, c.saturating_add(1), fg, bg, None, mods);
        }
        offset += gw;
    }
    if truncated && avail > 0 && offset >= marker_end && offset < text_width {
        let c = start_col.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        grid.set_cell(r, c, ELLIPSIS, fg, bg, None, mods);
    }
}

/// Paints `width` cells of row `r` from column `col` with `bg`.
fn fill_row(grid: &mut CellGrid, r: u16, col: u16, width: usize, bg: Color) {
    for offset in 0..width {
        let c = col.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        grid.set_cell(r, c, " ", bg, bg, None, CellModifiers::NONE);
    }
}

#[cfg(test)]
mod tests {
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
        };
        let mut short_grid = CellGrid::new(14, 10);
        render_cursor_float(&tall, (1, 0), &mut short_grid, &theme);
        assert_eq!(short_grid.row_text(8).trim(), "");
        assert_eq!(short_grid.row_text(9).trim(), "");
        assert!(short_grid.row_text(7).contains("1-4/10"));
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
}
