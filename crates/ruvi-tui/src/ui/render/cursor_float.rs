//! The float anchored at the cursor: diagnostics, hover and the completion menu.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use ruvi_core::editor::CursorFloatSnapshot;

use super::UiTheme;
use super::draw_rounded_box;
use super::pane::diagnostic_fg;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::sanitize::sanitize_text;
use crate::ui::selection::{SELECTION_MARKER_WIDTH, draw_selection_marker};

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
    let lines: Vec<String> = float
        .lines
        .iter()
        .map(|(_, l)| sanitize_text(l).into_owned())
        .collect();
    let text_width = lines
        .iter()
        .map(|l| UnicodeWidthStr::width(l.as_str()).saturating_add(marker_w))
        .chain(std::iter::once(
            UnicodeWidthStr::width(float.title.as_str()) + 2,
        ))
        .max()
        .unwrap_or(0)
        .min(MAX_WIDTH.min(usize::from(cols).saturating_sub(2)));
    let width = u16::try_from(text_width + 2).unwrap_or(cols);
    // Rows between the editor text and the bottom two lines (status, command).
    let below = rows.saturating_sub(cursor_row.saturating_add(3));
    let above = cursor_row;
    let wanted = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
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
    for (idx, ((severity, _), line)) in float.lines.iter().zip(&lines).take(max_lines).enumerate() {
        let fg = if float.plain {
            theme.float_fg
        } else {
            diagnostic_fg(*severity, theme)
        };
        let r = top
            .saturating_add(1)
            .saturating_add(u16::try_from(idx).unwrap_or(0));
        draw_float_line(
            grid,
            (r, col.saturating_add(1)),
            text_width,
            line,
            (fg, selectable, float.selected == Some(idx)),
            theme,
        );
    }
}

/// Paints a single row inside the cursor float, including its selection marker
/// gutter when the float is selectable.
fn draw_float_line(
    grid: &mut CellGrid,
    (r, start_col): (u16, u16),
    text_width: usize,
    line: &str,
    (fg, selectable, is_selected): (Color, bool, bool),
    theme: &UiTheme,
) {
    let bg = if is_selected {
        fill_row(grid, r, start_col, text_width, theme.dialog_selected_bg);
        theme.dialog_selected_bg
    } else {
        theme.float_bg
    };
    let mut offset = if selectable {
        draw_selection_marker(grid, r, start_col, text_width, is_selected, bg, theme)
    } else {
        0
    };
    let mods = if is_selected {
        CellModifiers::BOLD
    } else {
        CellModifiers::NONE
    };
    for g in line.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if gw == 0 {
            continue;
        }
        if offset.saturating_add(gw) > text_width {
            break;
        }
        let c = start_col.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        grid.set_cell(r, c, g, fg, bg, None, mods);
        if gw == 2 {
            grid.set_continuation(r, c.saturating_add(1), fg, bg, None, mods);
        }
        offset += gw;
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
                (DiagnosticSeverity::Hint, "alpha".into()),
                (DiagnosticSeverity::Hint, "beta".into()),
            ],
            plain: true,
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
    fn narrow_terminals_do_not_panic() {
        let theme = UiTheme::default();
        for (w, h) in [(5, 5), (8, 6), (12, 8), (19, 10)] {
            let mut grid = CellGrid::new(w, h);
            render_cursor_float(&completion_float(Some(0)), (1, 0), &mut grid, &theme);
        }
    }
}
