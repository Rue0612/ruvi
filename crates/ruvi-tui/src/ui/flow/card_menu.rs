//! The menu of a card (`map.actions`), over the map next to its card.

use ruvi_core::flow::map::{MapLayout, MapPlacement};
use ruvi_core::flow::{CardMenu, CardMenuLine, CardMenuRow};
use ruvi_core::layout::Rect;

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::overlays::{put_spans, width};
use crate::ui::render::{UiTheme, draw_rounded_box};
use crate::ui::selection::{SELECTION_MARKER_WIDTH, draw_selection_marker};

use super::cards::cards_canvas;
use super::{BORDER, PADDING};

/// Fewest empty columns between an action and its key.
const KEY_GAP: usize = 2;
/// Empty rows between the card and its menu.
const CARD_GAP: usize = 1;

/// What a click on an open menu landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardMenuHit {
    /// The line at this index.
    Row(usize),
    /// The border, or a line with no action.
    Border,
    /// Somewhere else.
    Outside,
}

/// The key shown for the line at `index`: its own, or for the first line
/// the one that opens the card (`enter`).
fn key_of(row: &CardMenuRow, index: usize, enter: &str) -> String {
    match row.key {
        Some(key) => key.to_string(),
        None if index == 0 => enter.to_owned(),
        None => String::new(),
    }
}

/// Where the menu sits, and the first line it shows.
struct Place {
    rect: Rect,
    first: usize,
}

/// Next to its card. A menu taller than the map scrolls with its selection.
fn place(
    menu: &CardMenu,
    map: (&MapLayout, MapPlacement),
    enter: &str,
    area: Rect,
) -> Option<Place> {
    let canvas = cards_canvas(area);
    let rows = usize::from(canvas.height);
    let (border, frame) = (usize::from(BORDER), usize::from(BORDER + 2 * PADDING));
    let lines = menu.lines();
    let wide = |line: &CardMenuLine<'_>| match *line {
        CardMenuLine::Row(index) => {
            let row = &menu.rows[index];
            let key = width(&key_of(row, index, enter));
            SELECTION_MARKER_WIDTH + width(&row.label) + KEY_GAP + key
        }
        CardMenuLine::Heading(text) => SELECTION_MARKER_WIDTH + width(text),
        CardMenuLine::Empty => 0,
    };
    let selected = CardMenuLine::Row(menu.selected);
    let selected = lines.iter().position(|line| *line == selected);
    let text = lines
        .iter()
        .map(wide)
        .chain([width(&menu.title)])
        .max()
        .unwrap_or(0);
    let tall = (lines.len() + border).min(rows);
    Some(Place {
        rect: beside_card(&menu.node, map, (text + frame, tall), area)?,
        first: (selected.unwrap_or(0) + 1).saturating_sub(tall.saturating_sub(border)),
    })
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
    let (right, top, bottom) = map.find(node).map_or((cols, 0, 0), |b| {
        let on_screen = |at: usize, pad: usize, scroll: usize| (at + pad).saturating_sub(scroll);
        let row = |y| on_screen(y, placement.pad_rows, placement.scroll_y);
        (
            on_screen(b.x + b.width, placement.pad_cols, placement.scroll_x),
            row(b.y),
            row(b.y + b.height),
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

/// Draws `menu` over the cards of the map drawn in `area`.
pub fn render_card_menu(
    menu: &CardMenu,
    map: (&MapLayout, MapPlacement),
    enter: &str,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some(Place { rect, first }) = place(menu, map, enter, area) else {
        return;
    };
    draw_rounded_box(
        grid,
        rect.row,
        rect.col,
        rect.width,
        rect.height,
        Some(&menu.title),
        theme.float_border_fg,
        theme.float_bg,
    );
    let text = usize::from(rect.width - BORDER - 2 * PADDING);
    let col = rect.col + 1 + PADDING;
    let after = |cells: usize| col + u16::try_from(cells).unwrap_or(0);
    let lines = menu.lines().into_iter().skip(first);
    for (row, line) in (rect.row + 1..rect.row + rect.height - 1).zip(lines) {
        let index = match line {
            CardMenuLine::Row(index) => index,
            CardMenuLine::Empty => continue,
            CardMenuLine::Heading(heading) => {
                let muted = theme.plugin_fg(PluginRole::Muted);
                let heading = (heading.to_owned(), muted, CellModifiers::NONE);
                let room = text.saturating_sub(SELECTION_MARKER_WIDTH);
                let at = after(SELECTION_MARKER_WIDTH);
                put_spans(grid, row, at, &[heading], room, theme.float_bg);
                continue;
            }
        };
        let line = &menu.rows[index];
        let selected = index == menu.selected;
        let (bg, weight) = if selected {
            (theme.dialog_selected_bg, CellModifiers::BOLD)
        } else {
            (theme.float_bg, CellModifiers::NONE)
        };
        for c in rect.col + 1..rect.col + rect.width - 1 {
            grid.set_cell(row, c, " ", theme.float_fg, bg, None, CellModifiers::NONE);
        }
        let marker = draw_selection_marker(grid, row, col, text, selected, bg, theme);
        let key = key_of(line, index, enter);
        let key_cells = width(&key);
        let room = text.saturating_sub(marker + key_cells + KEY_GAP);
        let label = (line.label.clone(), theme.float_fg, weight);
        put_spans(grid, row, after(marker), &[label], room, bg);
        let key = (key, theme.dialog_key_fg, CellModifiers::BOLD);
        let key_col = after(text.saturating_sub(key_cells));
        put_spans(grid, row, key_col, &[key], key_cells, bg);
    }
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
    let Some(Place { rect, first }) = place(menu, map, enter, area) else {
        return CardMenuHit::Outside;
    };
    let inside = |at: u16, start: u16, size: u16| at >= start && at < start + size;
    if !inside(col, rect.col, rect.width) || !inside(row, rect.row, rect.height) {
        return CardMenuHit::Outside;
    }
    let on_line = inside(col, rect.col + 1, rect.width - BORDER)
        && inside(row, rect.row + 1, rect.height - BORDER);
    let line = first + usize::from(row.saturating_sub(rect.row + 1));
    match menu.lines().get(line) {
        Some(CardMenuLine::Row(index)) if on_line => CardMenuHit::Row(*index),
        _ => CardMenuHit::Border,
    }
}

#[cfg(test)]
#[path = "card_menu_tests.rs"]
mod tests;
