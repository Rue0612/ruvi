//! One line that says where something is on a map, with the keys that work
//! there: the way to it on the left and the keys on the right.

use ruvi_core::layout::Rect;

use super::card_keys::{draw_keys_in, keys_cells};
use super::cards::{EDGE, KEY_GAP, trail_runs};
use super::map::put_text;
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::render::UiTheme;

/// Rows [`render_place`] takes.
pub const PLACE_ROWS: u16 = 1;

/// Draws `trail` and `keys` on the first row of `area`. The last step stays
/// when they don't all fit: the first ones go, and then the keys.
pub fn render_place(
    trail: &[String],
    keys: &[(String, String)],
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let row = Rect {
        height: PLACE_ROWS,
        ..area
    };
    super::map::clear(grid, row, theme);
    let width = usize::from(area.width.saturating_sub(2 * EDGE));
    let cells = |steps: &[String]| -> usize {
        let runs = trail_runs(steps, theme);
        runs.iter().map(|(text, _)| shown_width(text)).sum()
    };
    let last = trail.len().saturating_sub(1);
    let mut keys = keys;
    while !keys.is_empty() && cells(&trail[last..]) + KEY_GAP + keys_cells(keys) > width {
        keys = &keys[1..];
    }
    let taken = if keys.is_empty() {
        0
    } else {
        KEY_GAP + keys_cells(keys)
    };
    let mut steps = trail;
    while steps.len() > 1 && cells(steps) + taken > width {
        steps = &steps[1..];
    }
    let mut col = area.col + EDGE;
    let end = area.col + area.width.saturating_sub(EDGE);
    for (text, fg) in trail_runs(steps, theme) {
        let style = (fg, theme.bg, CellModifiers::NONE);
        let used = put_text(grid, (area.row, col), text, end.saturating_sub(col), style);
        col += u16::try_from(used).unwrap_or(0);
    }
    draw_keys_in(keys, row, grid, theme);
}

fn shown_width(text: &str) -> usize {
    use unicode_width::UnicodeWidthStr;
    crate::ui::sanitize::sanitize_text(text).as_ref().width()
}
