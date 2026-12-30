//! Draws the uses of what is under the cursor behind their text.

use super::diagnostic_draw::DiagnosticLayout;
use super::*;

/// Lights `uses`, bytes of `line`. Only cells with the plain background of the
/// row, `plain`, change: a selection, a search match and the like stay on top.
pub(super) fn draw_word_uses(
    grid: &mut CellGrid,
    row: u16,
    entry: &ruvi_core::display_map::VisualRowEntry,
    (line, uses): (&str, &[(usize, usize)]),
    layout: DiagnosticLayout<'_>,
    (plain, lit): (Color, Color),
) {
    for &range in uses {
        for col in layout.cells(entry, line, range) {
            let Some(cell) = grid.get(row, col).filter(|c| c.bg == plain).cloned() else {
                continue;
            };
            let mods = cell.modifiers | CellModifiers::MARKED_SUBTLE;
            if cell.is_continuation {
                grid.set_continuation(row, col, cell.fg, lit, cell.underline_color, mods);
            } else {
                let text = grid.resolve_grapheme(&cell.grapheme).to_owned();
                grid.set_cell(row, col, &text, cell.fg, lit, cell.underline_color, mods);
            }
        }
    }
}
