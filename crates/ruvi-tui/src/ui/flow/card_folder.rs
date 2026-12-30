//! The folder shape of a card: a tab with its label, then a line in the tab's
//! color to the card's width, over a tinted body. Every color comes from the
//! theme (AGENTS.md rule 4).

use ruvi_core::flow::FlowCardState;
use ruvi_core::flow::map::MapBox;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::{UiTheme, mix};
use crate::ui::sanitize::sanitize_text;

use super::map::{Canvas, put};

/// How far the body of a folder is from the map's background to the folder's
/// color, in thousandths.
const TINT: u16 = 140;
/// Empty columns of the tab before its label, and after it.
const TAB_BEFORE: usize = 2;
const TAB_AFTER: usize = 3;
/// The same two when the label needs the room.
const TIGHT: (usize, usize) = (1, 1);
/// The slope at the right end of the tab.
const TAB_END: &str = "▙";
/// From the tab to the card's right end.
const TAB_LINE: &str = "▁";

/// The background of the map. The terminal's own has no known color; a
/// float's stands for it then.
const fn ground(theme: &UiTheme) -> Color {
    match theme.bg {
        Color::Rgb(..) => theme.bg,
        _ => theme.float_bg,
    }
}

/// The background of the body of a folder of `color`.
pub(super) const fn folder_tint(color: Color, theme: &UiTheme) -> Color {
    mix(ground(theme), color, TINT)
}

/// The first row of the folder `b`.
pub(super) fn draw_tab(
    b: &MapBox,
    card: &FlowCardState,
    color: Color,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let label = sanitize_text(&card.label);
    let whole = TAB_BEFORE + label.as_ref().width() + TAB_AFTER;
    let (tab_before, tab_after) = if whole < b.width {
        (TAB_BEFORE, TAB_AFTER)
    } else {
        TIGHT
    };
    let room = b.width.saturating_sub(tab_before + tab_after + 1);
    let mut used = 0;
    let shown: Vec<_> = label
        .as_ref()
        .graphemes(true)
        .take_while(|g| {
            used += g.width();
            used <= room
        })
        .collect();
    let cells: usize = shown.iter().map(|g| g.width()).sum();
    let tab = (tab_before + cells + tab_after).min(b.width);

    let on_tab = (ground(theme), color, CellModifiers::BOLD);
    for dx in 0..tab {
        put(grid, canvas, (b.x + dx, b.y), " ", on_tab);
    }
    let mut x = b.x + tab_before;
    for g in shown {
        put(grid, canvas, (x, b.y), g, on_tab);
        x += g.width();
    }
    let beside = (color, theme.bg, CellModifiers::NONE);
    for dx in tab..b.width {
        let glyph = if dx == tab { TAB_END } else { TAB_LINE };
        put(grid, canvas, (b.x + dx, b.y), glyph, beside);
    }
}
