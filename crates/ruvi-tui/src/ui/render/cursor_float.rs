//! The float anchored at the cursor: diagnostics, hover and the completion menu.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use ruvi_core::editor::CursorFloatSnapshot;

use super::UiTheme;
use super::draw_rounded_box;
use super::pane::diagnostic_fg;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::sanitize::sanitize_text;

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
    let lines: Vec<String> = float
        .lines
        .iter()
        .map(|(_, l)| sanitize_text(l).into_owned())
        .collect();
    let text_width = lines
        .iter()
        .map(|l| UnicodeWidthStr::width(l.as_str()))
        .chain(std::iter::once(
            UnicodeWidthStr::width(float.title.as_str()) + 2,
        ))
        .max()
        .unwrap_or(0)
        .min(MAX_WIDTH.min(usize::from(cols) - 2));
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
        let r = top + 1 + u16::try_from(idx).unwrap_or(0);
        let bg = if float.selected == Some(idx) {
            fill_row(grid, r, col + 1, text_width, theme.dialog_selected_bg);
            theme.dialog_selected_bg
        } else {
            theme.float_bg
        };
        let mut offset = 0usize;
        for g in line.graphemes(true) {
            let gw = UnicodeWidthStr::width(g);
            if gw == 0 {
                continue;
            }
            if offset + gw > text_width {
                break;
            }
            let c = col + 1 + u16::try_from(offset).unwrap_or(0);
            grid.set_cell(r, c, g, fg, bg, None, CellModifiers::NONE);
            if gw == 2 {
                grid.set_continuation(r, c + 1, fg, bg, None, CellModifiers::NONE);
            }
            offset += gw;
        }
    }
}

/// Paints `width` cells of row `r` from column `col` with `bg`.
fn fill_row(grid: &mut CellGrid, r: u16, col: u16, width: usize, bg: Color) {
    for offset in 0..width {
        let c = col + u16::try_from(offset).unwrap_or(0);
        grid.set_cell(r, c, " ", bg, bg, None, CellModifiers::NONE);
    }
}
