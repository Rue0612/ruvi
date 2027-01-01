//! The map that is one open folder (decision 0140): its tab, its title and a
//! line over the ground its cards stand on, and the headings across it. Every
//! color comes from the theme (AGENTS.md rule 4).

use ruvi_core::flow::map::{MapBox, MapLayout};
use ruvi_core::flow::{FlowBorder, FlowCardState, FlowSpan, FlowStyle};
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

use super::card_folder::folder_tint;
use super::card_ink::{BLOCK_BAR, Ink, WAITING_BAR};
use super::card_links::faint;
use super::card_more::draw_more;
use super::card_pen::Pen;
use super::card_text::draw_line;
use super::cards::{BAR, CardPlace, CardsFrame, draw_card, on_the_way};
use super::folder_row::{around, draw_around};
use super::layers::style_color;
use super::map::{Canvas, Style, put};

/// How far the ground of the folder is from the map's background to a card's,
/// in thousandths, in a theme with `map_blocks`.
const GROUND: u16 = 500;
/// The line under the tab and the title, at the top of the row after them, so
/// that it goes on under both.
pub(super) const LINE: &str = "▔";
/// Empty columns at both sides of the label in its tab, and before the title.
const TAB_PAD: usize = 2;
/// Empty columns between two parts of a heading.
const GAP: usize = 2;
/// Columns of the progress bar of a heading.
const PROGRESS_COLS: usize = 12;
/// Columns of a heading before its text.
const HEADING_BAR: usize = 1;

fn cells(text: &str) -> usize {
    sanitize_text(text).as_ref().width()
}

/// The color of a folder: without a style, that of any other folder.
pub(super) fn color_of(card: &FlowCardState, theme: &UiTheme) -> Color {
    match card.style {
        FlowStyle::Default => theme.map.group_fg,
        style => style_color(style, theme),
    }
}

/// `theme` as the cards in `folder` see it: its ground is what is behind them.
pub(super) fn inside(folder: &MapBox, theme: &UiTheme) -> UiTheme {
    let color = folder.card.as_ref().map(|card| color_of(card, theme));
    let ground = match color {
        Some(color) if !theme.map.blocks => folder_tint(color, theme),
        _ => faint(theme, GROUND),
    };
    UiTheme {
        bg: ground,
        ..theme.clone()
    }
}

/// Draws the cards of an open folder in it.
pub(super) fn draw_in_folder(
    (map, folder): (&MapLayout, &MapBox),
    frame: CardsFrame<'_>,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    draw_around(map, canvas, grid, theme);
    let canvas = around(map, canvas);
    draw_card((folder, CardPlace::Map), canvas, grid, theme);
    let theme = &inside(folder, theme);
    for b in &map.boxes {
        let canvas = on_the_way(&b.id, frame.gliding, canvas);
        draw_card((b, CardPlace::Map), canvas, grid, theme);
    }
    if frame.gliding.is_empty() {
        draw_mine(map, canvas, grid, theme);
    }
    draw_more(map, canvas, grid, theme);
}

/// The bar of the selected heading goes on beside the cards under it.
fn draw_mine(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let mut boxes = map.boxes.iter().skip_while(|b| !b.selected);
    let Some((heading, card)) = boxes.next().and_then(heading) else {
        return;
    };
    let mine = boxes.take_while(|b| self::heading(b).is_none());
    let end = mine.map(|b| b.y + b.height).max().unwrap_or(0);
    let (glyph, style) = bar_of(card, theme);
    for y in heading.y + 1..end {
        put(grid, canvas, (heading.x, y), glyph, style);
    }
}

/// `b` with its card, when it is a heading.
fn heading(b: &MapBox) -> Option<(&MapBox, &FlowCardState)> {
    let card = b.card.as_ref()?;
    (card.border == FlowBorder::Heading).then_some((b, card))
}

/// The glyph and style of a heading's bar. A waiting heading uses a distinct
/// bar glyph and bold underline so its state is clear without color.
fn bar_of(card: &FlowCardState, theme: &UiTheme) -> (&'static str, Style) {
    let glyph = if card.waits {
        WAITING_BAR
    } else if theme.map.blocks {
        BLOCK_BAR
    } else {
        BAR
    };
    let mods = if card.waits {
        CellModifiers::BOLD | CellModifiers::UNDERLINE
    } else {
        CellModifiers::NONE
    };
    (glyph, (bar_color(card, theme), theme.bg, mods))
}

/// The color of the bar of a heading, which says that it waits.
fn bar_color(card: &FlowCardState, theme: &UiTheme) -> Color {
    if card.waits && theme.map.blocks {
        theme.waiting_block().1
    } else {
        color_of(card, theme)
    }
}

/// Fills `columns` of row `y`.
fn fill(
    (columns, y): (std::ops::Range<usize>, usize),
    glyph: &str,
    style: Style,
    canvas: Canvas,
    grid: &mut CellGrid,
) {
    for x in columns {
        put(grid, canvas, (x, y), glyph, style);
    }
}

/// Draws the open folder `b`: only its first row shows that it is selected.
pub(super) fn draw_open_folder(
    b: &MapBox,
    card: &FlowCardState,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let color = color_of(card, theme);
    let ground = inside(b, theme).bg;
    let end = b.x + b.width;
    let label = cells(&card.label);
    let tab = if label == 0 { 0 } else { label + 2 * TAB_PAD };
    let tab = b.x + tab.min(b.width);
    let (on_tab, tab_bg) = theme.block(color);
    let tab_style = (on_tab, tab_bg, CellModifiers::BOLD);
    fill((b.x..tab, b.y), " ", tab_style, canvas, grid);
    let (ink, bg) = if b.selected {
        (Ink::Block(theme.map.selected_fg), theme.map.selected_bg)
    } else {
        (Ink::Styled, theme.bg)
    };
    let beside = (theme.fg, bg, CellModifiers::NONE);
    fill((tab..end, b.y), " ", beside, canvas, grid);
    let on_ground = (color, ground, CellModifiers::NONE);
    for y in b.y + 1..b.y + b.height {
        let glyph = if y == b.y + 1 { LINE } else { " " };
        fill((b.x..end, y), glyph, on_ground, canvas, grid);
    }
    let mut pen = Pen {
        grid,
        canvas,
        at: (b.x + TAB_PAD, b.y),
        end: tab,
        bg: tab_bg,
        ink,
    };
    pen.write(&card.label, on_tab, CellModifiers::BOLD);
    (pen.at.0, pen.end, pen.bg) = (tab + TAB_PAD, end.saturating_sub(TAB_PAD), bg);
    draw_parts(&mut pen, b, card, &[], theme);
}

/// Draws the heading `b` on its first row: its box can be larger on the way
/// from one map to another.
pub(super) fn draw_heading(
    b: &MapBox,
    card: &FlowCardState,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let (ink, bg) = if b.selected {
        let selected = theme.map.selected_bg;
        let style = (theme.fg, selected, CellModifiers::NONE);
        fill((b.x..b.x + b.width, b.y), " ", style, canvas, grid);
        let (glyph, style) = bar_of(card, theme);
        put(grid, canvas, (b.x, b.y), glyph, style);
        (Ink::Block(theme.map.selected_fg), selected)
    } else {
        (Ink::Styled, theme.bg)
    };
    let mut pen = Pen {
        grid,
        canvas,
        at: (b.x + HEADING_BAR, b.y),
        end: (b.x + b.width).saturating_sub(HEADING_BAR),
        bg,
        ink,
    };
    if !card.label.is_empty() {
        let color = match ink {
            Ink::Block(ink) => ink,
            _ => color_of(card, theme),
        };
        pen.write(&format!("{} ", card.label), color, CellModifiers::BOLD);
    }
    let line = card.lines.first().map_or(&[][..], Vec::as_slice);
    draw_parts(&mut pen, b, card, line, theme);
}

/// The title, `line` and the status, one after the other. What the row has no
/// room for is cut from the line first, and never from the status.
fn draw_parts(
    pen: &mut Pen<'_>,
    b: &MapBox,
    card: &FlowCardState,
    line: &[FlowSpan],
    theme: &UiTheme,
) {
    let is_block = card.waits && theme.map.blocks;
    let status = card
        .status
        .as_ref()
        .filter(|status| !status.text.is_empty());
    let text = status.map_or_else(String::new, |status| {
        if is_block {
            format!(" {} ", status.text)
        } else {
            status.text.clone()
        }
    });
    let end = pen.end;
    if !text.is_empty() {
        pen.end = end.saturating_sub(cells(&text) + GAP).max(pen.at.0);
    }
    let is_muted = card.style == FlowStyle::Muted && card.label.is_empty();
    let (color, weight) = match pen.ink {
        Ink::Styled if is_muted => pen.ink.of(FlowStyle::Muted, pen.bg, theme),
        ink => (ink.plain(theme), CellModifiers::BOLD),
    };
    let marked = if b.selected {
        weight | CellModifiers::MARKED
    } else {
        weight
    };
    pen.write(&b.title, color, marked);
    if !line.is_empty() {
        pen.at.0 = (pen.at.0 + GAP).min(pen.end);
        let texts: usize = line.iter().map(|span| cells(&span.text)).sum();
        let bars = line.iter().filter(|span| span.progress.is_some()).count();
        let room = pen.end;
        pen.end = room.min(pen.at.0 + texts + bars * PROGRESS_COLS);
        draw_line(pen, line, theme);
        pen.end = room;
    }
    let Some(status) = status else {
        return;
    };
    pen.at.0 = (pen.at.0 + GAP).min(end);
    pen.end = end;
    if is_block {
        let (ink, fill) = theme.waiting_block();
        pen.bg = fill;
        pen.write(&text, ink, CellModifiers::BOLD);
    } else {
        pen.write_as(&text, status.style, theme);
    }
}

#[cfg(test)]
#[path = "card_open_folder_tests.rs"]
mod tests;
