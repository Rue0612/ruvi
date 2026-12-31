//! The links on a map of a program's parts. Those of the cards that use one
//! are dashed, and those to the cards it uses are solid, with an arrow head at
//! the end of each.
//!
//! From above ([`FlowLayout::Grid`]), the dashed ones leave under each card,
//! share one line down the gap at the left of the selected one, and enter it
//! there. The solid ones leave by its right and come from above. Cards that
//! are not whole on the screen get no line: the last row counts them.
//!
//! [`FlowLayout::Grid`]: ruvi_core::flow::FlowLayout

use std::collections::BTreeMap;

use ruvi_core::flow::FlowStyle;
use ruvi_core::flow::map::{MapBox, MapLayout};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

use super::card_contrast::muted_on;
use super::card_keys::keys_cells;
use super::card_links::HEAVY_GLYPHS;
use super::card_more::on_canvas;
use super::cards::{EDGE, KEY_GAP, KEYS_ROWS};
use super::layers::style_color;
use super::map::{
    Canvas, MAP_HEADER_ROWS, PIPE_DOWN, PIPE_LEFT, PIPE_RIGHT, PIPE_UP, Style, put, put_text,
};

/// Columns from the line of the links into a card to the card. The arrow head
/// is between the two.
const INTO: usize = 2;
const HEAD_RIGHT: &str = "▸";
const HEAD_DOWN: &str = "▾";
/// A straight piece of a dashed line.
const DASHED_DOWN: &str = "╏";
const DASHED_ACROSS: &str = "╍";
const SOLID_ACROSS: &str = "━";
/// Cells of a line in the last row, which says what it is.
const KEY_LINE: usize = 2;
/// Columns between two of the texts there.
const PART_GAP: u16 = 2;

/// Lines by map cell: the arms each has there.
type Cells = BTreeMap<(usize, usize), u8>;

/// Whether all of `b` is on the screen.
fn is_whole(b: &MapBox, canvas: Canvas) -> bool {
    let (x, y, width, height) = on_canvas(b, canvas);
    let (cols, rows) = (canvas.rect.width, canvas.rect.height);
    x >= 0
        && y >= 0
        && x + width <= isize::from(cols.cast_signed())
        && y + height <= isize::from(rows.cast_signed())
}

/// The selected card, those with an edge to it, and those it has an edge to.
/// One linked both ways is in both.
fn linked(map: &MapLayout) -> Option<(&MapBox, Vec<&MapBox>, Vec<&MapBox>)> {
    let selected = map.boxes.iter().position(|b| b.selected)?;
    let into = |at: usize| map.links.iter().any(|l| l.from == at && l.to == selected);
    let out = |at: usize| map.links.iter().any(|l| l.to == at && l.from == selected);
    let boxes = |of: &dyn Fn(usize) -> bool| -> Vec<&MapBox> {
        let of = (0..map.boxes.len()).filter(|at| of(*at));
        of.map(|at| &map.boxes[at]).collect()
    };
    Some((&map.boxes[selected], boxes(&into), boxes(&out)))
}

fn add(cells: &mut Cells, at: (usize, usize), arms: u8) {
    *cells.entry(at).or_default() |= arms;
}

/// A line from the column `from` to `to` in `row`, its ends included.
fn across(cells: &mut Cells, row: usize, from: usize, to: usize) {
    let (left, right) = (from.min(to), from.max(to));
    for x in left..right {
        add(cells, (x, row), PIPE_RIGHT);
        add(cells, (x + 1, row), PIPE_LEFT);
    }
}

/// A line from the row `from` to `to` in `column`, its ends included.
fn down(cells: &mut Cells, column: usize, from: usize, to: usize) {
    for y in from.min(to)..from.max(to) {
        add(cells, (column, y), PIPE_DOWN);
        add(cells, (column, y + 1), PIPE_UP);
    }
}

/// Draws the links of the selected card, when it is on the screen.
pub(super) fn draw_grid_links(
    map: &MapLayout,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some((card, into, out)) = linked(map) else {
        return;
    };
    if !is_whole(card, canvas) {
        return;
    }
    let shown = |cards: Vec<&MapBox>| -> Vec<(usize, usize, usize)> {
        let cards = cards.into_iter().filter(|b| is_whole(b, canvas));
        cards
            .map(|b| (b.x + b.width / 2, b.y, b.y + b.height))
            .collect()
    };
    let mut lines = Lines::new(canvas, grid, theme);
    let middle = card.middle_row();

    let into = shown(into);
    let (mut dashed, line) = (Cells::new(), card.x.saturating_sub(INTO));
    for &(x, _, under) in &into {
        add(&mut dashed, (x, under), PIPE_UP);
        across(&mut dashed, under, x, line);
        down(&mut dashed, line, under, middle);
    }
    if !into.is_empty() {
        add(&mut dashed, (line, middle), PIPE_RIGHT);
    }
    lines.dashed(&dashed);

    let out = shown(out);
    let (mut solid, line) = (Cells::new(), card.x + card.width);
    for &(x, top, _) in &out {
        let over = top.saturating_sub(1);
        across(&mut solid, over, line, x);
        down(&mut solid, line, middle, over);
    }
    if !out.is_empty() {
        add(&mut solid, (line, middle), PIPE_LEFT);
    }
    lines.solid(&solid);

    if !into.is_empty() {
        lines.head((card.x - 1, middle), HEAD_RIGHT);
    }
    for (x, top, _) in out {
        lines.head((x, top.saturating_sub(1)), HEAD_DOWN);
    }
}

/// Draws the links of the one part `map` is of, its first card: from under
/// each card over it into it, and from under it to each card under it.
pub(super) fn draw_part_links(
    map: &MapLayout,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some((part, others)) = map.boxes.split_first() else {
        return;
    };
    let (over, under): (Vec<_>, Vec<_>) = others.iter().partition(|b| b.y < part.y);
    let mut lines = Lines::new(canvas, grid, theme);
    let middle = |b: &MapBox| b.x + b.width / 2;
    let column = middle(part);

    // The line that all share runs in the middle of the gap beside the
    // explanation, which is taller than the card.
    let edges = map.detail.as_ref().map(|d| (d.y, d.y + d.height));
    let (first, last) = edges.unwrap_or((part.y, part.y + part.height));
    if let Some(row) = over.first().map(|b| b.y + b.height) {
        let shared = row + first.saturating_sub(row + 1) / 2;
        let mut cells = Cells::new();
        for card in &over {
            add(&mut cells, (middle(card), row), PIPE_UP);
            down(&mut cells, middle(card), row, shared);
            across(&mut cells, shared, middle(card), column);
        }
        down(&mut cells, column, shared, part.y.saturating_sub(1));
        lines.dashed(&cells);
        lines.head((column, part.y.saturating_sub(1)), HEAD_DOWN);
    }
    if let Some(row) = under.first().map(|b| b.y.saturating_sub(1)) {
        let shared = last + row.saturating_sub(last) / 2;
        let mut cells = Cells::new();
        add(&mut cells, (column, part.y + part.height), PIPE_UP);
        down(&mut cells, column, part.y + part.height, shared);
        for card in &under {
            across(&mut cells, shared, column, middle(card));
            down(&mut cells, middle(card), shared, row);
        }
        lines.solid(&cells);
        for card in &under {
            lines.head((middle(card), row), HEAD_DOWN);
        }
    }
}

/// What the lines are drawn on.
struct Lines<'a> {
    canvas: Canvas,
    grid: &'a mut CellGrid,
    style: Style,
}

impl<'a> Lines<'a> {
    fn new(canvas: Canvas, grid: &'a mut CellGrid, theme: &UiTheme) -> Self {
        let color = style_color(FlowStyle::Info, theme);
        Self {
            canvas,
            grid,
            style: (color, theme.bg, CellModifiers::NONE),
        }
    }

    fn dashed(&mut self, cells: &Cells) {
        for (&at, &arms) in cells {
            let glyph = match arms {
                arms if arms == PIPE_UP | PIPE_DOWN => DASHED_DOWN,
                arms if arms == PIPE_LEFT | PIPE_RIGHT => DASHED_ACROSS,
                arms => HEAVY_GLYPHS[usize::from(arms)].unwrap_or(" "),
            };
            self.head(at, glyph);
        }
    }

    fn solid(&mut self, cells: &Cells) {
        for (&at, &arms) in cells {
            self.head(at, HEAVY_GLYPHS[usize::from(arms)].unwrap_or(" "));
        }
    }

    fn head(&mut self, at: (usize, usize), glyph: &str) {
        put(self.grid, self.canvas, at, glyph, self.style);
    }
}

/// What the selected card is called where its name has no room.
const NO_NAME: &str = "it";

/// Texts beside each other in the last row, each with its color.
type KeyPart = Vec<(String, Color)>;

/// The columns `parts` take, with the empty ones between them.
fn cells(parts: &[KeyPart]) -> usize {
    let texts = parts.iter().flatten();
    let texts: usize = texts.map(|(text, _)| text.as_str().width()).sum();
    texts + usize::from(PART_GAP) * parts.len().saturating_sub(1)
}

/// Says at the left end of the last row what the two lines are, and how many
/// linked cards are not whole on the screen. The name of the card goes first
/// when the keys leave no room for it.
pub(super) fn draw_line_key(
    map: &MapLayout,
    keys: &[(String, String)],
    (canvas, area): (Canvas, Rect),
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some((card, into, out)) = linked(map) else {
        return;
    };
    if area.height <= MAP_HEADER_ROWS {
        return;
    }
    let mut off: Vec<&str> = into
        .iter()
        .chain(&out)
        .filter(|b| !is_whole(b, canvas))
        .map(|b| b.id.as_str())
        .collect();
    off.sort_unstable();
    off.dedup();
    let name = sanitize_text(&card.title);
    let line = style_color(FlowStyle::Info, theme);
    let muted = muted_on(theme.bg, theme);
    let texts = |name: &str| {
        let mut parts: Vec<KeyPart> = Vec::new();
        if !into.is_empty() {
            let dashed = (DASHED_ACROSS.repeat(KEY_LINE), line);
            parts.push(vec![dashed, (format!(" uses {name}"), muted)]);
        }
        if !out.is_empty() {
            let solid = (SOLID_ACROSS.repeat(KEY_LINE), line);
            parts.push(vec![solid, (format!(" {name} uses"), muted)]);
        }
        if !off.is_empty() {
            parts.push(vec![(format!("+{} off screen", off.len()), muted)]);
        }
        parts
    };
    let room = usize::from(area.width.saturating_sub(2 * EDGE));
    let room = room.saturating_sub(keys_cells(keys) + KEY_GAP);
    let mut parts = texts(&name);
    if cells(&parts) > room {
        parts = texts(NO_NAME);
    }
    while cells(&parts) > room {
        parts.pop();
    }
    let row = area.row + area.height - KEYS_ROWS;
    let mut col = area.col + EDGE;
    for part in parts {
        for (text, color) in part {
            let style = (color, theme.bg, CellModifiers::NONE);
            let used = put_text(grid, (row, col), &text, area.width, style);
            col += u16::try_from(used).unwrap_or(0);
        }
        col += PART_GAP;
    }
}

#[cfg(test)]
#[path = "grid_links_tests.rs"]
mod tests;
