//! The text box of a card, over the map next to its card.

use ruvi_core::flow::CardTyping;
use ruvi_core::flow::map::{MapLayout, MapPlacement};
use ruvi_core::layout::Rect;

use crate::ui::block::{Block, RIGHT_PAD, TEXT_AT, draw_block, tint_bar};
use crate::ui::docked_input::{DockedInputView, docked_input_rows, render_input_box};
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::render::UiTheme;

use super::card_menu::beside_card;
use super::cards::cards_canvas;
use super::step_card::WRITING_KEYS;

/// Width of the box, on a map that has the room.
const BOX_WIDTH: u16 = 60;
/// Blank columns on each side of the text in its field.
const FIELD_PAD: u16 = 1;
/// Between who gets the text and what the action does.
const TITLE_SEPARATOR: &str = " · ";

/// Draws the text box over the cards of the map drawn in `area`. Returns the
/// screen `(row, col)` of its cursor.
pub fn render_card_typing(
    typing: &CardTyping,
    map: (&MapLayout, MapPlacement),
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) -> Option<(u16, u16)> {
    let view = DockedInputView {
        subject: None,
        notes: &[],
        warnings: &[],
        prompt: "",
        placeholder: &typing.placeholder,
        input: &typing.input,
        focused: true,
    };
    let title = [&typing.title, TITLE_SEPARATOR, &typing.label].concat();
    let mut block = Block {
        role: None,
        title: &title,
        beside: "",
        keys: &WRITING_KEYS,
        airy: true,
    };
    let wide = BOX_WIDTH.min(area.width);
    let field_width = wide.saturating_sub(TEXT_AT + RIGHT_PAD);
    let rows = docked_input_rows(&view, field_width.saturating_sub(2 * FIELD_PAD));
    let tall = |block: &Block| block.size(0, usize::from(rows)).1;
    // The empty rows go first on a small screen.
    block.airy = tall(&block) <= cards_canvas(area).height;
    let size = (usize::from(wide), usize::from(tall(&block)));
    let rect = beside_card(&typing.node, map, size, area)?;
    let field = draw_block(grid, rect, &block, theme);
    tint_bar(grid, rect, theme.float_border_fg, theme);
    let (fg, bg) = (theme.float_fg, theme.float_bg);
    for row in field.row..field.row + field.height {
        for col in field.col..field.col + field.width {
            grid.set_cell(row, col, " ", fg, bg, None, CellModifiers::NONE);
        }
    }
    let inside = Rect {
        col: field.col + FIELD_PAD,
        width: field.width.saturating_sub(2 * FIELD_PAD),
        ..field
    };
    render_input_box(&view, inside, bg, grid, theme)
}
