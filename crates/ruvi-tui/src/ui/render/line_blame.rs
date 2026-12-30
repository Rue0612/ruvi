//! Who last changed the cursor's line, after its text (`git_signs.blame_line`).

use unicode_width::UnicodeWidthChar;

use crate::ui::CellGrid;
use crate::ui::{CellModifiers, UiTheme, sanitize_text};

/// Spaces between the text of the line and the message.
const SPACING: u16 = 4;

/// The text part of one screen row.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) row: u16,
    pub(super) start: u16,
    pub(super) end: u16,
}

/// Writes `message` in the color of the line numbers after what the row
/// already shows, as far as it fits.
pub(super) fn render(grid: &mut CellGrid, room: Room, message: &str, theme: &UiTheme) {
    let written = (room.start..room.end).rev().find(|&col| {
        let cell = grid.get(room.row, col);
        cell.is_some_and(|c| c.is_continuation || grid.resolve_grapheme(&c.grapheme) != " ")
    });
    let after = written.map_or(room.start, |col| col + 1);
    let mut col = after.saturating_add(SPACING);
    for ch in sanitize_text(message).chars() {
        let width = UnicodeWidthChar::width(ch).unwrap_or(0);
        let width = u16::try_from(width).unwrap_or(0);
        if width == 0 {
            continue;
        }
        if col.saturating_add(width) > room.end {
            return;
        }
        // Over the row's own background, such as the cursor line's.
        let Some(bg) = grid.get(room.row, col).map(|cell| cell.bg) else {
            return;
        };
        let (fg, mods) = (theme.gutter_fg, CellModifiers::NONE);
        grid.set_cell_with_char(room.row, col, ch, fg, bg, None, mods);
        if width == 2 {
            grid.set_continuation(room.row, col + 1, fg, bg, None, mods);
        }
        col += width;
    }
}
