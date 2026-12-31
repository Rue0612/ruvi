//! The menu of a card (`map.actions`), over the map next to its card.

use ruvi_core::flow::map::{MapBox, MapLayout, MapPlacement};
use ruvi_core::flow::{CardMenu, CardMenuLine, CardMenuRow, FlowBorder};
use ruvi_core::layout::Rect;

use crate::ui::block::{Block, draw_block};
use crate::ui::block_row::{BlockRow, select_block_row};
use crate::ui::grid::{CellGrid, CellModifiers, CursorShape};
use crate::ui::overlays::{put_spans, width};
use crate::ui::render::{PluginRole, UiTheme};

use super::cards::cards_canvas;
use super::{BORDER, PADDING};

/// Columns between a key and its label.
const KEY_GAP: usize = 2;
/// The line after a heading.
const LINE: &str = "\u{2500}";
/// What `<CR>` shows as.
const ENTER_GLYPH: &str = "\u{23ce}";
/// Columns of blank and line left after a heading.
const AFTER_NAME: usize = 3;
/// Empty rows between the card and its menu.
const CARD_GAP: usize = 1;

/// What a click on an open menu landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardMenuHit {
    /// The line at this index.
    Row(usize),
    /// The title, or a line with no action.
    Border,
    /// Somewhere else.
    Outside,
}

/// The key shown for the line at `index`: its own, or for the first line
/// the one that opens the card (`enter`).
fn key_of(row: &CardMenuRow, index: usize, enter: &str) -> String {
    match row.key {
        Some(key) => key.to_string(),
        None if index > 0 => String::new(),
        None if enter == "<CR>" => ENTER_GLYPH.to_owned(),
        None => enter.to_owned(),
    }
}

/// Columns of the widest key.
fn key_cols(menu: &CardMenu, enter: &str) -> usize {
    let keys = menu.rows.iter().enumerate();
    let widths = keys.map(|(index, row)| width(&key_of(row, index, enter)));
    widths.max().unwrap_or(0)
}

/// Where the menu sits, the lines it shows, and what its title's row says.
struct Place {
    rect: Rect,
    first: usize,
    /// Which lines are shown, when not all of them fit.
    shown: String,
}

impl Place {
    fn block<'a>(&'a self, menu: &'a CardMenu) -> Block<'a> {
        Block {
            title: &menu.title,
            beside: &self.shown,
            ..Block::default()
        }
    }
}

/// Next to its card. A menu taller than the map scrolls with its selection.
fn place(
    menu: &CardMenu,
    map: (&MapLayout, MapPlacement),
    enter: &str,
    area: Rect,
) -> Option<Place> {
    let rows = usize::from(cards_canvas(area).height);
    let lines = menu.lines();
    let before_label = key_cols(menu, enter) + KEY_GAP;
    let wide = |line: &CardMenuLine<'_>| match *line {
        CardMenuLine::Row(index) => before_label + width(&menu.rows[index].label),
        CardMenuLine::Heading(text) => width(text) + AFTER_NAME,
        CardMenuLine::Empty => 0,
    };
    let text = lines.iter().map(wide).max().unwrap_or(0);
    let mut place = Place {
        rect: Rect::default(),
        first: 0,
        shown: String::new(),
    };
    let (_, tall) = place.block(menu).size(text, lines.len());
    let tall = usize::from(tall).min(rows);
    let title_rows = 1;
    let visible = tall.saturating_sub(title_rows);
    let selected = CardMenuLine::Row(menu.selected);
    let selected = lines.iter().position(|line| *line == selected);
    place.first = (selected.unwrap_or(0) + 1).saturating_sub(visible);
    if visible < lines.len() {
        let last = place.first + visible;
        place.shown = format!("{}\u{2013}{last} of {}", place.first + 1, lines.len());
    }
    let (wide, _) = place.block(menu).size(text, lines.len());
    place.rect = beside_card(&menu.node, map, (usize::from(wide), tall), area)?;
    Some(place)
}

/// Where a box of `wide` by `tall` cells sits next to card `node`: under it,
/// else above it, else as low as it fits; its right side at the card's.
/// `None` when the map has no room for a box.
pub(super) fn beside_card(
    node: &str,
    (map, placement): (&MapLayout, MapPlacement),
    (wide, tall): (usize, usize),
    area: Rect,
) -> Option<Rect> {
    let canvas = cards_canvas(area);
    let (cols, rows) = (usize::from(canvas.width), usize::from(canvas.height));
    if cols <= usize::from(BORDER + 2 * PADDING) || rows <= usize::from(BORDER) {
        return None;
    }
    let (wide, tall) = (wide.min(cols), tall.min(rows));
    // A folder and its headings are as wide as the map, with their name at the
    // left, and only the first row of the folder is its own.
    let folder = map.open_folder().filter(|b| b.id == node);
    let is_heading = |b: &MapBox| {
        let card = b.card.as_ref();
        card.is_some_and(|card| card.border == FlowBorder::Heading)
    };
    let boxes = folder.or_else(|| map.find(node)).map(|b| {
        if folder.is_some() || is_heading(b) {
            (b.x + wide, b.y, b.y + 1)
        } else {
            (b.x + b.width, b.y, b.y + b.height)
        }
    });
    let (right, top, bottom) = boxes.map_or((cols, 0, 0), |(end, top, bottom)| {
        let on_screen = |at: usize, pad: usize, scroll: usize| (at + pad).saturating_sub(scroll);
        let row = |y| on_screen(y, placement.pad_rows, placement.scroll_y);
        (
            on_screen(end, placement.pad_cols, placement.scroll_x),
            row(top),
            row(bottom),
        )
    });
    let below = bottom + CARD_GAP;
    let row = if below + tall <= rows {
        below
    } else {
        top.checked_sub(tall + CARD_GAP).unwrap_or(rows - tall)
    };
    let col = right.saturating_sub(wide).min(cols - wide);
    let cells = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    Some(Rect {
        row: canvas.row + cells(row),
        col: canvas.col + cells(col),
        width: cells(wide),
        height: cells(tall),
    })
}

/// Draws `menu` over the cards of the map drawn in `area`: one block
/// (`ui::block`), each key before its action, as the right-click menu.
pub fn render_card_menu(
    menu: &CardMenu,
    map: (&MapLayout, MapPlacement),
    enter: &str,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some(place) = place(menu, map, enter, area) else {
        return;
    };
    let inner = draw_block(grid, place.rect, &place.block(menu), theme);
    let text = usize::from(inner.width);
    let keys = key_cols(menu, enter);
    let lines = menu.lines().into_iter().skip(place.first);
    for (row, line) in (inner.row..inner.row + inner.height).zip(lines) {
        match line {
            CardMenuLine::Empty => {}
            CardMenuLine::Heading(heading) => {
                put_heading(grid, (row, inner.col), heading, text, theme);
            }
            CardMenuLine::Row(index) => {
                let selected = index == menu.selected;
                let (look, weight) = if selected {
                    let look = select_block_row(grid, row, place.rect, theme);
                    grid.set_cursor(Some((row, inner.col)), CursorShape::Block);
                    (look, CellModifiers::BOLD)
                } else {
                    (BlockRow::plain(theme.block_bg()), CellModifiers::NONE)
                };
                let line = &menu.rows[index];
                let key = key_of(line, index, enter);
                let pad = " ".repeat(keys.saturating_sub(width(&key)) + KEY_GAP);
                let spans = [
                    (key, theme.dialog_key_fg, CellModifiers::BOLD),
                    (pad, theme.float_fg, CellModifiers::NONE),
                    (line.label.clone(), theme.float_fg, weight),
                ];
                look.put(grid, (row, inner.col), &spans, text);
            }
        }
    }
}

/// A heading and the thin line after it.
fn put_heading(
    grid: &mut CellGrid,
    (row, col): (u16, u16),
    heading: &str,
    room: usize,
    theme: &UiTheme,
) {
    let muted = theme.plugin_fg(PluginRole::Muted);
    let line = LINE.repeat(room.saturating_sub(width(heading) + 1));
    let spans = [
        (format!("{heading} "), muted, CellModifiers::NONE),
        (line, muted, CellModifiers::NONE),
    ];
    put_spans(grid, row, col, &spans, room, theme.block_bg());
}

/// What of `menu` is at screen `(col, row)`.
#[must_use]
pub fn hit_test_card_menu(
    menu: &CardMenu,
    map: (&MapLayout, MapPlacement),
    enter: &str,
    area: Rect,
    (col, row): (u16, u16),
) -> CardMenuHit {
    let Some(place) = place(menu, map, enter, area) else {
        return CardMenuHit::Outside;
    };
    let rect = place.rect;
    let inside = |at: u16, start: u16, size: u16| at >= start && at < start + size;
    if !inside(col, rect.col, rect.width) || !inside(row, rect.row, rect.height) {
        return CardMenuHit::Outside;
    }
    let inner = place.block(menu).content(rect);
    let on_line = inside(row, inner.row, inner.height);
    let line = place.first + usize::from(row.saturating_sub(inner.row));
    match menu.lines().get(line) {
        Some(CardMenuLine::Row(index)) if on_line => CardMenuHit::Row(*index),
        _ => CardMenuHit::Border,
    }
}

#[cfg(test)]
#[path = "card_menu_tests.rs"]
mod tests;
