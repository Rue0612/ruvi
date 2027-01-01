//! How many cards of a map are off the screen on each side, at that side.

use ruvi_core::flow::map::{MapBox, MapLayout};
use ruvi_core::flow::{FlowBorder, FlowStyle};
use ruvi_core::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::render::UiTheme;

use super::layers::style_color;
use super::map::{Canvas, put_text};

/// Empty columns between a notice and a card or the edge.
const GAP: u16 = 1;

/// The cards off each side of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Hidden {
    left: usize,
    right: usize,
    above: usize,
    below: usize,
}

/// A card as `(column, row, width, height)` of `canvas`, negative off its
/// left and top.
pub(super) fn on_canvas(b: &MapBox, canvas: Canvas) -> (isize, isize, isize, isize) {
    let (left, top) = canvas.origin();
    (
        b.x.cast_signed() + left,
        b.y.cast_signed() + top,
        b.width.cast_signed(),
        b.height.cast_signed(),
    )
}

/// Whether nothing of `b` is on the screen. The lines of a folder with no
/// label can go on under it.
pub(super) fn is_off(b: &MapBox, canvas: Canvas) -> bool {
    let (x, y, width, height) = on_canvas(b, canvas);
    let lines = b.card.as_ref().map_or(0, |card| card.lines.len());
    let height = height + lines.cast_signed();
    let (cols, rows) = (canvas.rect.width, canvas.rect.height);
    x + width <= 0
        || y + height <= 0
        || x >= isize::from(cols.cast_signed())
        || y >= isize::from(rows.cast_signed())
}

/// Whether `b` is a line over cards of an open folder, and no card itself.
fn is_heading(b: &MapBox) -> bool {
    let card = b.card.as_ref();
    card.is_some_and(|card| card.border == FlowBorder::Heading)
}

/// Counts the cards whose middle is off the screen.
fn hidden(map: &MapLayout, canvas: Canvas) -> Hidden {
    let (cols, rows) = (canvas.rect.width, canvas.rect.height);
    let (cols, rows) = (
        isize::from(cols.cast_signed()),
        isize::from(rows.cast_signed()),
    );
    let mut hidden = Hidden::default();
    for b in map.boxes.iter().filter(|b| !is_heading(b)) {
        let (x, y, width, height) = on_canvas(b, canvas);
        let (x, y) = (x + width / 2, y + height / 2);
        let side = match (x, y) {
            _ if x >= cols => &mut hidden.right,
            _ if x < 0 => &mut hidden.left,
            _ if y >= rows => &mut hidden.below,
            _ if y < 0 => &mut hidden.above,
            _ => continue,
        };
        *side += 1;
    }
    hidden
}

/// Whether none of `boxes` touches the `wide` cells at `(col, row)` of
/// `canvas`.
fn is_free<'a>(
    mut boxes: impl Iterator<Item = &'a MapBox>,
    canvas: Canvas,
    (col, row): (u16, u16),
    wide: u16,
) -> bool {
    let (col, row) = (
        isize::from(col.cast_signed()),
        isize::from(row.cast_signed()),
    );
    let (from, to) = (col - 1, col + isize::from(wide.cast_signed()) + 1);
    !boxes.any(|b| {
        let (x, y, width, height) = on_canvas(b, canvas);
        x < to && x + width > from && y <= row && row < y + height
    })
}

/// Whether nothing is drawn yet on the `wide` cells at `(col, row)` of `rect`.
fn is_blank(grid: &CellGrid, rect: Rect, (col, row): (u16, u16), wide: u16) -> bool {
    let from = (rect.col + col).saturating_sub(GAP);
    (from..rect.col + col + wide + GAP).all(|col| {
        let cell = grid.get(rect.row + row, col);
        cell.is_none_or(|cell| grid.resolve_grapheme(&cell.grapheme).trim().is_empty())
    })
}

/// `size` positions, the ones nearest to the middle first.
fn from_middle(size: u16) -> impl Iterator<Item = u16> {
    let middle = size / 2;
    let near = (0..=middle).flat_map(move |d| [middle.checked_add(d), middle.checked_sub(d)]);
    near.flatten().filter(move |at| *at < size)
}

/// How many cards one side hides, what says so, and the cells it may start
/// at, best first.
type Notice = (usize, String, Vec<(u16, u16)>);

/// The notice of each side of `canvas`.
fn notices(hidden: Hidden, canvas: Canvas) -> [Notice; 4] {
    let (cols, rows) = (canvas.rect.width, canvas.rect.height);
    let beside = |text: &str, at_right: bool| -> Vec<_> {
        let end = cols.saturating_sub(cells(text) + GAP);
        let col = if at_right { end } else { GAP };
        from_middle(rows).map(|row| (col, row)).collect()
    };
    let along = |text: &str, row: u16| -> Vec<_> {
        let cols = from_middle(cols.saturating_sub(cells(text)));
        cols.map(|col| (col, row)).collect()
    };
    let left = format!("◂ {} more", hidden.left);
    let right = format!("{} more ▸", hidden.right);
    let above = format!("▴ {} more", hidden.above);
    let below = format!("▾ {} more", hidden.below);
    let spots = [
        beside(&left, false),
        beside(&right, true),
        along(&above, 0),
        along(&below, rows.saturating_sub(1)),
    ];
    let [on_left, on_right, on_top, on_bottom] = spots;
    [
        (hidden.left, left, on_left),
        (hidden.right, right, on_right),
        (hidden.above, above, on_top),
        (hidden.below, below, on_bottom),
    ]
}

fn cells(text: &str) -> u16 {
    u16::try_from(text.width()).unwrap_or(u16::MAX)
}

/// Says at each side of the map how many cards are off the screen there, in
/// a place no card has.
pub(super) fn draw_more(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    let rect = canvas.rect;
    let style = (
        style_color(FlowStyle::Ok, theme),
        theme.bg,
        CellModifiers::BOLD,
    );
    for (count, text, spots) in notices(hidden(map, canvas), canvas) {
        let wide = cells(&text);
        if count == 0 || wide + 2 * GAP > rect.width {
            continue;
        }
        // A heading only takes the cells of its text, unless it is selected.
        let solid = || {
            let boxes = map.boxes.iter();
            boxes.filter(|b| b.selected || !is_heading(b))
        };
        let is_blank = |at: &&(u16, u16)| is_blank(grid, rect, **at, wide);
        // Beside the lines between cards, or else over one.
        let beside = spots
            .iter()
            .filter(|at| is_free(solid(), canvas, **at, wide))
            .find(is_blank);
        let over = || {
            let mut spots = spots.iter();
            spots.find(|at| is_free(map.boxes.iter(), canvas, **at, wide))
        };
        if let Some(&(col, row)) = beside.or_else(over) {
            let at = (rect.row + row, rect.col + col);
            put_text(grid, at, &text, wide, style);
        }
    }
}

#[cfg(test)]
#[path = "card_more_tests.rs"]
mod tests;
