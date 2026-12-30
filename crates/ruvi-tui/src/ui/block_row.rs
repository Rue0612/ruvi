//! The rows of a list in a block, and how the selected one stands out
//! (decision 0128). Every list draws its selected row with
//! [`select_block_row`] and takes the colors of its texts from the
//! [`BlockRow`] it answers with.

use ruvi_core::layout::Rect;

use crate::ui::block::BAR;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::overlays::{Span, put_spans};
use crate::ui::render::UiTheme;
use crate::ui::render::contrast::{LEAST_CONTRAST, readable_on};

/// The gap between the stripe and the block of a selected row, drawn in the
/// middle of the bar's column: what is left of it is the stripe, what is
/// right of it is where the block starts.
const GAP: &str = "\u{2503}";

/// The text of a selected row that is a full block of color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ink {
    text: Color,
    found: Color,
}

/// What the texts of a row are drawn on, and in which colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockRow {
    /// The background of the row.
    pub bg: Color,
    selected: bool,
    ink: Option<Ink>,
}

impl BlockRow {
    /// A row on `bg` that is not selected.
    #[must_use]
    pub const fn plain(bg: Color) -> Self {
        Self {
            bg,
            selected: false,
            ink: None,
        }
    }

    /// The colors of a selected row. [`select_block_row`] also fills it.
    #[must_use]
    pub fn selected(theme: &UiTheme) -> Self {
        let bg = theme.dialog_selected_bg;
        let ink = theme.dialog_selected_fg.map(|text| Ink {
            text,
            found: readable_on(theme.statusline_mode_bg, bg, LEAST_CONTRAST),
        });
        Self {
            bg,
            selected: true,
            ink,
        }
    }

    /// Whether this is the selected row.
    #[must_use]
    pub const fn is_selected(self) -> bool {
        self.selected
    }

    /// The color of a text that is `own` in the other rows. A theme that sets
    /// `dialog_selected_fg` gives all of a selected row that color, so a
    /// color must never be the only thing that says something.
    #[must_use]
    pub const fn fg(self, own: Color) -> Color {
        match self.ink {
            Some(ink) => ink.text,
            None => own,
        }
    }

    /// The color of the letters that a search found, `own` in the other rows.
    /// On a full block they keep the hue of found letters, as dark or light
    /// as it takes to read them.
    #[must_use]
    pub const fn found_fg(self, own: Color) -> Color {
        match self.ink {
            Some(ink) => ink.found,
            None => own,
        }
    }

    /// The attributes of a text that has `own` in the other rows: all text on
    /// a full block is bold.
    #[must_use]
    pub fn weight(self, own: CellModifiers) -> CellModifiers {
        if self.ink.is_some() {
            own | CellModifiers::BOLD
        } else {
            own
        }
    }

    /// Writes `spans`, none of which a search found, in the row's colors.
    pub fn put(self, grid: &mut CellGrid, (row, col): (u16, u16), spans: &[Span], room: usize) {
        let spans: Vec<Span> = spans
            .iter()
            .map(|(text, fg, own)| (text.clone(), self.fg(*fg), self.weight(*own)))
            .collect();
        put_spans(grid, row, col, &spans, room, self.bg);
    }
}

/// Fills `row` of the block in `area` as the selected one. Without colors the
/// row is in reverse video. Answers the colors for the row's texts.
///
/// The row has another background, and the bar in the color of the keys. In a
/// theme that sets `dialog_selected_fg` it is a full block of color, set apart
/// by a stripe of the same color and a gap that shows what is behind the row.
pub fn select_block_row(grid: &mut CellGrid, row: u16, area: Rect, theme: &UiTheme) -> BlockRow {
    let look = BlockRow::selected(theme);
    let behind = grid.get(row, area.col).map_or(look.bg, |cell| cell.bg);
    let marked = CellModifiers::MARKED;
    for col in area.col..area.col.saturating_add(area.width) {
        grid.set_cell_with_char(row, col, ' ', theme.float_fg, look.bg, None, marked);
    }
    let (mark, fg) = match look.ink {
        // The terminal's own background can't be the color of a text.
        Some(_) if behind == Color::Reset => (" ", theme.float_fg),
        Some(_) => (GAP, behind),
        None => (BAR, theme.float_border_fg),
    };
    grid.set_cell(row, area.col, mark, fg, look.bg, None, marked);
    look
}

#[cfg(test)]
#[path = "block_row_tests.rs"]
mod tests;
