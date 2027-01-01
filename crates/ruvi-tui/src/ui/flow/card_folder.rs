//! The folder shape of a card: a tab with its label, then a line in the tab's
//! color to the card's width, over a tinted body. Every color comes from the
//! theme (AGENTS.md rule 4).

use ruvi_core::flow::FlowCardState;
use ruvi_core::flow::map::{MapBox, MapBoxKind};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::{UiTheme, mix};
use crate::ui::sanitize::sanitize_text;

use super::card_ink::Ink;
use super::card_pen::Pen;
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
pub(super) const TAB_LINE: &str = "▁";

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

/// Columns of the tab of a folder with no label.
const PLAIN_TAB: usize = 9;

/// The row of the title of a folder with no label, whose lines leave it
/// `free` rows: in the middle of what is under the tab, or higher when the
/// lines would else go on under the folder.
pub(super) fn plain_top(b: &MapBox, free: usize) -> usize {
    let middle = 1 + b.height.saturating_sub(2) / 2;
    middle.min(free).max(1)
}

/// Draws a folder with no label: a small tab over its body, both of `bg`. An
/// open one has its name on the tab.
pub(super) fn draw_plain(
    b: &MapBox,
    bg: Color,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let name = sanitize_text(&b.title);
    let is_open = b.kind == MapBoxKind::Open;
    let tab = if is_open {
        PLAIN_TAB.max(2 * TAB_BEFORE + name.as_ref().width())
    } else {
        PLAIN_TAB
    };
    let style = (theme.fg, bg, CellModifiers::NONE);
    for dy in 0..b.height {
        let wide = if dy == 0 { tab.min(b.width) } else { b.width };
        for dx in 0..wide {
            put(grid, canvas, (b.x + dx, b.y + dy), " ", style);
        }
    }
    if is_open {
        let mut pen = Pen {
            grid,
            canvas,
            at: (b.x + TAB_BEFORE, b.y),
            end: b.x + tab.min(b.width),
            bg,
            ink: Ink::Styled,
        };
        pen.write(&name, theme.fg, CellModifiers::BOLD);
    }
}

#[cfg(test)]
#[path = "card_folder_tests.rs"]
mod tests;
