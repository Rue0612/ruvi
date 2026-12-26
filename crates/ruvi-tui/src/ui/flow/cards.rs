//! The [`FlowLayout::Around`](ruvi_core::flow::FlowLayout) map: one line of
//! text on top, the cards and their links, and the keys at the bottom. Every
//! color comes from the theme (AGENTS.md rule 4).

use ruvi_core::flow::map::{CARD_COLUMN_GAP, MapBox, MapLayout, MapPlacement};
use ruvi_core::flow::{FlowBorder, FlowSpan, FlowStyle};
use ruvi_core::layout::Rect;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::PluginRole;
use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

use super::layers::style_color;
use super::map::{
    Canvas, MAP_HEADER_ROWS, PIPE_DOWN, PIPE_LEFT, PIPE_RIGHT, PIPE_UP, Style, clear, put,
    put_pipe, put_text,
};

/// Rows of the tab below the cards: the keys.
const KEYS_ROWS: u16 = 1;
/// Empty columns at both ends of the first and last row.
const EDGE: u16 = 1;
/// Empty columns between two keys.
const KEY_GAP: usize = 3;
/// The bar on the left of a card with no border.
const BAR: &str = "▎";
/// Between the steps of the trail to a hub's own map.
const TRAIL_SEPARATOR: &str = " › ";
/// Empty columns between a title and the status at its right end.
const STATUS_GAP: usize = 1;
/// Column of the label in the top border.
const LABEL_COL: usize = 2;

/// Corners from the top left, clockwise, then the horizontal and vertical
/// line of a border.
const fn glyphs(border: FlowBorder) -> Option<[&'static str; 6]> {
    match border {
        FlowBorder::None => None,
        FlowBorder::Double => Some(["╔", "╗", "╝", "╚", "═", "║"]),
        FlowBorder::Rounded => Some(["╭", "╮", "╯", "╰", "─", "│"]),
        FlowBorder::Dashed => Some(["┌", "┐", "┘", "└", "╌", "┆"]),
    }
}

/// The part of `area` the cards take.
#[must_use]
pub const fn cards_canvas(area: Rect) -> Rect {
    Rect {
        row: area.row + MAP_HEADER_ROWS,
        height: area.height.saturating_sub(MAP_HEADER_ROWS + KEYS_ROWS),
        ..area
    }
}

/// What the tab shows around the cards.
#[derive(Clone, Copy, Debug)]
pub struct CardsFrame<'a> {
    /// The map's title, first step of the trail to a hub's own map.
    pub title: &'a str,
    /// The line on top of the whole map.
    pub summary: &'a [FlowSpan],
    /// Keys and what they do.
    pub keys: &'a [(String, String)],
}

fn text_color(style: FlowStyle, theme: &UiTheme) -> Color {
    match style {
        FlowStyle::Default => theme.fg,
        style => style_color(style, theme),
    }
}

/// Draws the cards of `map` in `area`, placed as `placement` says.
pub fn render_cards(
    map: &MapLayout,
    placement: MapPlacement,
    frame: CardsFrame<'_>,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    clear(grid, area, theme);
    draw_header(map, frame, area, grid, theme);
    let canvas = Canvas {
        rect: cards_canvas(area),
        placement,
    };
    let link = (theme.map.link_fg, theme.bg, CellModifiers::NONE);
    for l in &map.links {
        if let (Some(from), Some(to)) = (map.boxes.get(l.from), map.boxes.get(l.to)) {
            draw_link(from, to, canvas, grid, link);
        }
    }
    for b in &map.boxes {
        draw_card(b, canvas, grid, theme);
    }
    draw_keys(frame.keys, area, grid, theme);
}

/// The id of the card at screen `(col, row)`.
#[must_use]
pub fn hit_test_cards(
    map: &MapLayout,
    placement: MapPlacement,
    area: Rect,
    (col, row): (u16, u16),
) -> Option<&str> {
    let canvas = cards_canvas(area);
    let at = (col.checked_sub(canvas.col)?, row.checked_sub(canvas.row)?);
    if at.0 >= canvas.width || at.1 >= canvas.height {
        return None;
    }
    let (x, y) = placement.to_map((usize::from(at.0), usize::from(at.1)))?;
    map.hit_test(x, y)
}

/// The summary, or the trail to the hub whose map this is.
fn draw_header(
    map: &MapLayout,
    frame: CardsFrame<'_>,
    area: Rect,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let muted = theme.plugin_fg(PluginRole::Muted);
    let mut runs: Vec<(&str, Color)> = Vec::new();
    if let Some(level) = &map.level {
        runs.extend([(frame.title, muted), (TRAIL_SEPARATOR, muted)]);
        runs.push((level, theme.fg));
    } else {
        let summary = frame.summary.iter();
        runs.extend(summary.map(|s| (s.text.as_str(), text_color(s.style, theme))));
    }
    let mut col = area.col + EDGE;
    let end = area.col + area.width.saturating_sub(EDGE);
    for (text, fg) in runs {
        let style = (fg, theme.bg, CellModifiers::NONE);
        let used = put_text(grid, (area.row, col), text, end.saturating_sub(col), style);
        col += u16::try_from(used).unwrap_or(0);
    }
}

/// Columns the last row has for the keys.
fn keys_width(area: Rect) -> usize {
    usize::from(area.width.saturating_sub(2 * EDGE))
}

/// Columns `keys` take in the last row.
fn keys_cells(keys: &[(String, String)]) -> usize {
    let cells = |(key, desc): &(String, String)| {
        key.as_str().width() + 1 + sanitize_text(desc).as_ref().width()
    };
    keys.iter().map(cells).sum::<usize>() + KEY_GAP * keys.len().saturating_sub(1)
}

/// Whether the last row of `area` has room for all of `keys`.
#[must_use]
pub fn keys_fit(keys: &[(String, String)], area: Rect) -> bool {
    keys_cells(keys) <= keys_width(area)
}

/// The keys at the right end of the last row. When they don't all fit, the
/// first ones go.
fn draw_keys(keys: &[(String, String)], area: Rect, grid: &mut CellGrid, theme: &UiTheme) {
    if area.height <= MAP_HEADER_ROWS {
        return;
    }
    let row = area.row + area.height - KEYS_ROWS;
    let width = keys_width(area);
    let mut shown = keys;
    while !keys_fit(shown, area) {
        shown = &shown[1..];
    }
    let mut used = width - keys_cells(shown);
    let key_fg = (
        theme.plugin_fg(PluginRole::Key),
        theme.bg,
        CellModifiers::NONE,
    );
    let desc_fg = (
        theme.plugin_fg(PluginRole::Muted),
        theme.bg,
        CellModifiers::NONE,
    );
    for (key, desc) in shown {
        for (text, style, gap) in [(key, key_fg, 1), (desc, desc_fg, KEY_GAP)] {
            let col = area.col + EDGE + u16::try_from(used).unwrap_or(0);
            let max = u16::try_from(width.saturating_sub(used)).unwrap_or(0);
            used += put_text(grid, (row, col), text, max, style) + gap;
        }
    }
}

/// A link from a hub: straight up or down in its own column, behind the
/// cards between them; else out of its side and up or down the gap beside it.
fn draw_link(from: &MapBox, to: &MapBox, canvas: Canvas, grid: &mut CellGrid, style: Style) {
    let (row_from, row_to) = (from.middle_row(), to.middle_row());
    let (top, bottom) = (row_from.min(row_to), row_from.max(row_to));
    if from.x == to.x {
        let x = from.x + from.width / 2;
        for y in top..=bottom {
            put_pipe(grid, canvas, (x, y), PIPE_UP | PIPE_DOWN, style);
        }
        return;
    }
    let right = to.x > from.x;
    let (start, end) = if right {
        (from.x + from.width, to.x)
    } else {
        (to.x + to.width, from.x)
    };
    // One turn for all the links of a side, so they share the line.
    let turn = if right {
        start + CARD_COLUMN_GAP / 2
    } else {
        end - CARD_COLUMN_GAP / 2
    };
    let sides = PIPE_LEFT | PIPE_RIGHT;
    if row_from == row_to {
        for x in start..end {
            put_pipe(grid, canvas, (x, row_from), sides, style);
        }
        return;
    }
    let (hub_arm, card_arm) = if right {
        (PIPE_LEFT, PIPE_RIGHT)
    } else {
        (PIPE_RIGHT, PIPE_LEFT)
    };
    for x in start..end {
        let beside_hub = (x < turn) == right;
        if x != turn {
            let row = if beside_hub { row_from } else { row_to };
            put_pipe(grid, canvas, (x, row), sides, style);
        }
    }
    for y in top..=bottom {
        let mut arms = 0;
        if y > top {
            arms |= PIPE_UP;
        }
        if y < bottom {
            arms |= PIPE_DOWN;
        }
        if y == row_from {
            arms |= hub_arm;
        }
        if y == row_to {
            arms |= card_arm;
        }
        put_pipe(grid, canvas, (turn, y), arms, style);
    }
}

/// Text inside a card, cut with `…` at its end.
struct Pen<'a> {
    grid: &'a mut CellGrid,
    canvas: Canvas,
    at: (usize, usize),
    /// The column after the last one it may use.
    end: usize,
    bg: Color,
}

impl Pen<'_> {
    fn write(&mut self, text: &str, fg: Color, weight: CellModifiers) {
        let clean = sanitize_text(text);
        let style = (fg, self.bg, weight);
        let mut left = clean.as_ref().width();
        for g in clean.graphemes(true) {
            let cells = g.width();
            let room = self.end.saturating_sub(self.at.0);
            if cells == 0 || room == 0 {
                continue;
            }
            if left > room && cells + super::ELLIPSIS.width() > room {
                put(self.grid, self.canvas, self.at, super::ELLIPSIS, style);
                self.at.0 = self.end;
                return;
            }
            put(self.grid, self.canvas, self.at, g, style);
            self.at.0 += cells;
            left -= cells;
        }
    }
}

fn draw_card(b: &MapBox, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let Some(card) = &b.card else {
        return;
    };
    let border = glyphs(card.border);
    let bg = match (b.selected, border) {
        (true, _) => theme.map.selected_bg,
        (false, None) => theme.map.node_bg,
        (false, Some(_)) => theme.bg,
    };
    let line = (style_color(card.style, theme), bg, CellModifiers::NONE);
    for dy in 0..b.height {
        for dx in 0..b.width {
            put(grid, canvas, (b.x + dx, b.y + dy), " ", line);
        }
    }
    let inset = if let Some(glyphs) = border {
        draw_border(b, glyphs, canvas, grid, line);
        1
    } else {
        for dy in 0..b.height {
            put(grid, canvas, (b.x, b.y + dy), BAR, line);
        }
        0
    };
    let left = b.x + inset + 1;
    let mut pen = Pen {
        grid,
        canvas,
        at: (left, b.y + inset),
        end: b.x + b.width - inset - 1,
        bg,
    };
    let end = pen.end;
    let status = card.status.as_ref().map(|s| (s, s.text.as_str().width()));
    if let Some((status, cells)) = status {
        pen.at.0 = end.saturating_sub(cells).max(left);
        pen.write(
            &status.text,
            text_color(status.style, theme),
            CellModifiers::NONE,
        );
        pen.end = end.saturating_sub(cells + STATUS_GAP).max(left);
        pen.at.0 = left;
    }
    if !card.label.is_empty() {
        if border.is_some() {
            pen.at = (b.x + LABEL_COL, b.y);
            pen.end = end;
            pen.write(&format!(" {} ", card.label), line.0, CellModifiers::NONE);
            pen.at = (left, b.y + inset);
        } else {
            let muted = theme.plugin_fg(PluginRole::Muted);
            pen.write(&format!("{} ", card.label), muted, CellModifiers::NONE);
        }
    }
    pen.write(&b.title, theme.fg, CellModifiers::BOLD);
    pen.end = end;
    for (row, spans) in (b.y + inset + 1..).zip(&card.lines) {
        pen.at = (left, row);
        for span in spans {
            pen.write(
                &span.text,
                text_color(span.style, theme),
                CellModifiers::NONE,
            );
        }
    }
}

fn draw_border(
    b: &MapBox,
    [top_left, top_right, bottom_right, bottom_left, across, down]: [&str; 6],
    canvas: Canvas,
    grid: &mut CellGrid,
    style: Style,
) {
    let (right, bottom) = (b.x + b.width - 1, b.y + b.height - 1);
    for x in b.x + 1..right {
        put(grid, canvas, (x, b.y), across, style);
        put(grid, canvas, (x, bottom), across, style);
    }
    for y in b.y + 1..bottom {
        put(grid, canvas, (b.x, y), down, style);
        put(grid, canvas, (right, y), down, style);
    }
    for (at, glyph) in [
        ((b.x, b.y), top_left),
        ((right, b.y), top_right),
        ((right, bottom), bottom_right),
        ((b.x, bottom), bottom_left),
    ] {
        put(grid, canvas, at, glyph, style);
    }
}

#[cfg(test)]
#[path = "cards_tests.rs"]
mod tests;
