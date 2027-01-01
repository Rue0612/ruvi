//! The rows of a list in a block, and how the selected one stands out
//! (decision 0128). Every list draws its selected row with
//! [`select_block_row`] and takes the colors of its texts from the
//! [`BlockRow`] it answers with.

use ruvi_core::layout::Rect;

use crate::ui::block::BAR;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::overlays::{Span, put_spans};
use crate::ui::render::UiTheme;
use crate::ui::render::contrast::{LEAST_CONTRAST, contrast, readable_on};

/// The gap between the stripe and the block of a selected row, drawn in the
/// middle of the bar's column: what is left of it is the stripe, what is
/// right of it is where the block starts.
const GAP: &str = "\u{2503}";
/// The non-color waiting cue placed beside the left bar of a waiting card,
/// matching the `▲` convention of [`crate::ui::block::CARE_MARK`].
const WAIT_MARK: &str = "\u{25b2}";

/// The text of a selected row that is a full block of color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ink {
    text: Color,
    found: Color,
    /// Whether all of it is bold.
    bold: bool,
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
        let ink = theme.boxes.selected_fg.map(|text| Ink {
            text,
            found: readable_on(theme.found_fg(theme.statusline_mode_bg), bg, LEAST_CONTRAST),
            bold: true,
        });
        Self {
            bg,
            selected: true,
            ink,
        }
    }

    /// The colors of the rows of the selected message of a chat, which can be
    /// long: its texts keep their weight (decision 0131).
    #[must_use]
    pub fn message(theme: &UiTheme) -> Self {
        Self {
            bg: theme.chat_selected_bg(),
            selected: true,
            ink: theme.transcript.selected_fg.map(|text| Ink {
                text,
                found: text,
                bold: false,
            }),
        }
    }

    /// Whether this is the selected row.
    #[must_use]
    pub const fn is_selected(self) -> bool {
        self.selected
    }

    /// Whether it is a full block of color, with one color for its texts.
    #[must_use]
    pub const fn is_full(self) -> bool {
        self.ink.is_some()
    }

    /// The color of a text that is `own` in the other rows. A theme that sets
    /// `dialog_selected_fg` gives all of a selected row that color, so a
    /// color must never be the only thing that says something. Without it the
    /// text is as light or dark as it takes to read it on the selected row.
    #[must_use]
    pub fn fg(self, own: Color) -> Color {
        self.ink.map_or_else(|| self.own_fg(own), |ink| ink.text)
    }

    /// `own` on this row when it isn't a full block. The terminal's own color
    /// isn't known, so it stays.
    fn own_fg(self, own: Color) -> Color {
        if self.selected && contrast(own, self.bg).is_some() {
            readable_on(own, self.bg, LEAST_CONTRAST)
        } else {
            own
        }
    }

    /// The color of a bar or a line that is `own` in the other rows: it says
    /// nothing that must be read, so it can stay faint.
    #[must_use]
    pub const fn line_fg(self, own: Color) -> Color {
        match self.ink {
            Some(ink) => ink.text,
            None => own,
        }
    }

    /// The color of a text that is `own` elsewhere, as light or dark as it
    /// takes to read it on this row.
    #[must_use]
    pub fn readable_fg(self, own: Color) -> Color {
        readable_on(self.fg(own), self.bg, LEAST_CONTRAST)
    }

    /// The color of the letters that a search found, `own` in the other rows.
    /// On a full block they keep the hue of found letters, as dark or light
    /// as it takes to read them.
    #[must_use]
    pub fn found_fg(self, own: Color) -> Color {
        self.ink.map_or_else(|| self.own_fg(own), |ink| ink.found)
    }

    /// The attributes of a text that has `own` in the other rows: all text on
    /// the full block of a list is bold, and any selected row is marked for
    /// `NO_COLOR` reverse video.
    #[must_use]
    pub fn weight(self, own: CellModifiers) -> CellModifiers {
        let mut mods = match self.ink {
            Some(ink) if ink.bold => own | CellModifiers::BOLD,
            _ => own,
        };
        if self.selected {
            mods |= CellModifiers::MARKED;
        }
        mods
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
    select_care_row(grid, row, area, None, theme)
}

/// [`select_block_row`] in a block whose bar says that it needs `care`. A full
/// block of color starts after that bar, which stays; the rest of the bar's
/// column is the gap.
pub(super) fn select_care_row(
    grid: &mut CellGrid,
    row: u16,
    area: Rect,
    care: Option<Color>,
    theme: &UiTheme,
) -> BlockRow {
    let look = BlockRow::selected(theme);
    let behind = grid.get(row, area.col).map_or(look.bg, |cell| cell.bg);
    let marked = CellModifiers::MARKED;
    for col in area.col..area.col.saturating_add(area.width) {
        grid.set_cell_with_char(row, col, ' ', theme.float_fg, look.bg, None, marked);
    }
    match (look.is_full(), care) {
        (true, Some(bar)) => {
            grid.set_cell(row, area.col, BAR, bar, behind, None, CellModifiers::NONE);
        }
        (true, None) => put_gap(grid, (row, area.col), look, behind),
        (false, _) => {
            let bar = theme.float_border_fg;
            grid.set_cell(row, area.col, BAR, bar, look.bg, None, marked);
        }
    }
    look
}

/// Fills `row` of the block in `area` as a row of a card, some lines that are
/// one choice (decision 0142). `chosen`: the cursor is on the card. `waits`:
/// it needs the user, and its bar says so in the color of what does. Answers
/// the colors for the row's texts.
pub fn card_block_row(
    grid: &mut CellGrid,
    row: u16,
    area: Rect,
    (chosen, waits): (bool, bool),
    theme: &UiTheme,
) -> BlockRow {
    let look = if chosen {
        BlockRow::selected(theme)
    } else {
        BlockRow::plain(theme.card_bg())
    };
    let behind = grid.get(row, area.col).map_or(look.bg, |cell| cell.bg);
    let mark = if chosen {
        CellModifiers::MARKED
    } else {
        CellModifiers::NONE
    };
    for col in area.col..area.col.saturating_add(area.width) {
        grid.set_cell_with_char(row, col, ' ', theme.float_fg, look.bg, None, mark);
    }
    if look.is_full() && !waits {
        put_gap(grid, (row, area.col), look, behind);
        return look;
    }
    let bar = match (waits, chosen) {
        (true, _) => theme.waiting_block().1,
        (false, true) => theme.float_border_fg,
        (false, false) => theme.gutter_fg,
    };
    // Beside a full block, the bar stands on what is behind it.
    let bg = if look.is_full() { behind } else { look.bg };
    grid.set_cell(row, area.col, BAR, bar, bg, None, mark);
    if waits && area.width > 1 {
        let fg = look.readable_fg(bar);
        grid.set_cell(
            row,
            area.col.saturating_add(1),
            WAIT_MARK,
            fg,
            look.bg,
            None,
            mark,
        );
    }
    look
}

/// Draws the stripe and the gap at the left of a full block of color, over a
/// row whose background is `behind`.
pub(super) fn put_gap(grid: &mut CellGrid, (row, col): (u16, u16), look: BlockRow, behind: Color) {
    let (mark, fg) = if behind == Color::Reset {
        // The terminal's own background can't be the color of a text.
        (" ", look.fg(look.bg))
    } else {
        (GAP, behind)
    };
    grid.set_cell(row, col, mark, fg, look.bg, None, CellModifiers::MARKED);
}

#[cfg(test)]
#[path = "block_row_tests.rs"]
mod tests;
