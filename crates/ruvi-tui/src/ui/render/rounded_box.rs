//! Rounded-corner floating box drawing primitive.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::sanitize::sanitize_text;

/// Draws a rounded-corner border box (`╭ ─ ╮ │ ╰ ╯`) and clears its interior to `bg`.
///
/// Any unsafe control characters in `title` are stripped by the sanitizer. Out-of-bounds
/// coordinates are clipped safely to `grid` dimensions.
#[expect(clippy::too_many_arguments, reason = "box drawing primitive")]
pub fn draw_rounded_box(
    grid: &mut CellGrid,
    row: u16,
    col: u16,
    width: u16,
    height: u16,
    title: Option<&str>,
    border_fg: Color,
    bg: Color,
) {
    if width < 2 || height < 2 || row >= grid.height() || col >= grid.width() {
        return;
    }

    let right = col.saturating_add(width - 1);
    let bottom = row.saturating_add(height - 1);

    // Clear interior
    for r in (row + 1)..bottom {
        if r >= grid.height() {
            break;
        }
        for c in (col + 1)..right {
            if c >= grid.width() {
                break;
            }
            grid.set_cell_with_char(r, c, ' ', border_fg, bg, None, CellModifiers::NONE);
        }
    }

    // Corners
    grid.set_cell_with_char(row, col, '╭', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(row, right, '╮', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(bottom, col, '╰', border_fg, bg, None, CellModifiers::NONE);
    grid.set_cell_with_char(bottom, right, '╯', border_fg, bg, None, CellModifiers::NONE);

    // Horizontal borders
    for c in (col + 1)..right {
        if c >= grid.width() {
            break;
        }
        grid.set_cell_with_char(row, c, '─', border_fg, bg, None, CellModifiers::NONE);
        grid.set_cell_with_char(bottom, c, '─', border_fg, bg, None, CellModifiers::NONE);
    }

    // Vertical borders
    for r in (row + 1)..bottom {
        if r >= grid.height() {
            break;
        }
        grid.set_cell_with_char(r, col, '│', border_fg, bg, None, CellModifiers::NONE);
        grid.set_cell_with_char(r, right, '│', border_fg, bg, None, CellModifiers::NONE);
    }

    // Optional sanitized title on top border
    if let Some(raw_title) = title
        && width >= 4
    {
        let clean = sanitize_text(raw_title);
        let max_title_cols = usize::from(width - 4);
        let mut cur_col = col + 2;
        let mut used = 0usize;
        let mut wrote_any = false;
        for g in clean.graphemes(true) {
            let gw = UnicodeWidthStr::width(g);
            if gw == 0 {
                continue;
            }
            if used + gw > max_title_cols || cur_col >= right {
                break;
            }
            if gw == 2 && cur_col + 1 >= right {
                break;
            }
            if !wrote_any {
                grid.set_cell_with_char(
                    row,
                    col + 1,
                    ' ',
                    border_fg,
                    bg,
                    None,
                    CellModifiers::NONE,
                );
                wrote_any = true;
            }
            grid.set_cell(row, cur_col, g, border_fg, bg, None, CellModifiers::BOLD);
            if gw == 2 {
                grid.set_continuation(row, cur_col + 1, border_fg, bg, None, CellModifiers::BOLD);
            }
            cur_col = cur_col.saturating_add(u16::try_from(gw).unwrap_or(1));
            used += gw;
        }
        if wrote_any && cur_col < right {
            grid.set_cell_with_char(row, cur_col, ' ', border_fg, bg, None, CellModifiers::NONE);
        }
    }
}
