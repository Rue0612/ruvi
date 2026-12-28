//! The text box of a card, over the map next to its card.

use ruvi_core::flow::CardTyping;
use ruvi_core::flow::map::{MapLayout, MapPlacement};
use ruvi_core::layout::Rect;

use crate::ui::docked_input::{DockedInputView, docked_input_rows, render_docked_input};
use crate::ui::grid::CellGrid;
use crate::ui::render::{UiTheme, draw_rounded_box};

use super::card_menu::beside_card;
use super::{BORDER, PADDING};

/// Width of the box, its border included, on a map that has the room.
const BOX_WIDTH: u16 = 60;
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
        notes: &[],
        warnings: &[],
        prompt: "",
        placeholder: &typing.placeholder,
        input: &typing.input,
        focused: true,
    };
    let frame = BORDER + 2 * PADDING;
    let wide = BOX_WIDTH.min(area.width);
    let tall = docked_input_rows(&view, wide.saturating_sub(frame)) + BORDER;
    let size = (usize::from(wide), usize::from(tall));
    let rect = beside_card(&typing.node, map, size, area)?;
    let title = [&typing.title, TITLE_SEPARATOR, &typing.label].concat();
    draw_rounded_box(
        grid,
        rect.row,
        rect.col,
        rect.width,
        rect.height,
        Some(&title),
        theme.float_border_fg,
        theme.float_bg,
    );
    let inside = Rect {
        row: rect.row + BORDER / 2,
        col: rect.col + BORDER / 2 + PADDING,
        width: rect.width.saturating_sub(frame),
        height: rect.height.saturating_sub(BORDER),
    };
    render_docked_input(&view, inside, grid, theme)
}
