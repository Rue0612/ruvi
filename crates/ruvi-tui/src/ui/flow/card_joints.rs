//! Where links meet cards with a light or double border. A line that stops in
//! the cell beside a border leaves half a cell empty, so the border gets a
//! glyph that reaches out to the link. Filled cards need none.

use std::collections::BTreeMap;

use ruvi_core::flow::map::MapBox;

use crate::ui::grid::{CellGrapheme, CellGrid, CellModifiers, Color};

use super::card_links::Rank;
use super::map::{Canvas, put};

/// The side of a card a link comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Above,
    Below,
    Left,
    Right,
}

#[derive(Clone, Copy)]
struct Joint {
    side: Side,
    rank: Rank,
    color: Color,
    /// Whether the link ends there: it goes to the card, not out of it.
    ends: bool,
}

/// The joints of the links of one map, to draw once the cards are drawn.
#[derive(Clone, Default)]
pub(super) struct Joints(BTreeMap<(usize, usize), Joint>);

impl Joints {
    /// Remembers that a link meets `card` on `side`, `at` that column of its
    /// top or bottom, or that row of its left or right.
    pub(super) fn add(&mut self, card: &MapBox, at: usize, side: Side, rank: Rank, color: Color) {
        let cell = cell_of(card, at, side);
        let new = Joint {
            side,
            rank,
            color,
            ends: false,
        };
        let joint = self.0.entry(cell).or_insert(new);
        if rank > joint.rank {
            *joint = new;
        }
    }

    /// Says that the link just added ends at the cell of `card` that
    /// [`Self::add`] gives for `at` and `side`.
    pub(super) fn end(&mut self, card: &MapBox, at: usize, side: Side) {
        if let Some(joint) = self.0.get_mut(&cell_of(card, at, side)) {
            joint.ends = true;
        }
    }

    /// Says that links end wherever these joints meet `card`.
    pub(super) fn end_all(&mut self, card: &MapBox) {
        let columns = card.x..card.x + card.width;
        let rows = card.y..card.y + card.height;
        for ((x, y), joint) in &mut self.0 {
            joint.ends |= columns.contains(x) && rows.contains(y);
        }
    }

    /// Draws an arrow head before each card a link ends at.
    pub(super) fn draw_heads(&self, canvas: Canvas, grid: &mut CellGrid, bg: Color) {
        for (&(x, y), joint) in self.0.iter().filter(|(_, joint)| joint.ends) {
            let (at, head) = match joint.side {
                Side::Above => (y.checked_sub(1).map(|y| (x, y)), "▾"),
                Side::Below => (Some((x, y + 1)), "▴"),
                Side::Left => (x.checked_sub(1).map(|x| (x, y)), "▸"),
                Side::Right => (Some((x + 1, y)), "◂"),
            };
            if let Some(at) = at {
                let style = (joint.color, bg, CellModifiers::NONE);
                put(grid, canvas, at, head, style);
            }
        }
    }

    /// Adds those of `other`.
    pub(super) fn merge(&mut self, other: &Self) {
        for (&cell, &new) in &other.0 {
            let joint = self.0.entry(cell).or_insert(new);
            let ends = joint.ends || new.ends;
            if new.rank > joint.rank {
                *joint = new;
            }
            joint.ends = ends;
        }
    }

    /// Joins each link to the border it meets. Other cards, and text on a
    /// border, stay as they are.
    pub(super) fn draw(&self, canvas: Canvas, grid: &mut CellGrid) {
        for (&at, joint) in &self.0 {
            let cell = canvas
                .cell(at.0, at.1)
                .and_then(|(row, col)| grid.get(row, col));
            let Some((glyph, bg)) = cell.and_then(|cell| {
                let CellGrapheme::Inline(border) = &cell.grapheme else {
                    return None;
                };
                Some((glyph(border.as_str(), *joint)?, cell.bg))
            }) else {
                continue;
            };
            put(
                grid,
                canvas,
                at,
                glyph,
                (joint.color, bg, CellModifiers::NONE),
            );
        }
    }
}

/// The cell of `card` a link meets on `side`, `at` that column or row.
const fn cell_of(card: &MapBox, at: usize, side: Side) -> (usize, usize) {
    match side {
        Side::Above => (at, card.y),
        Side::Below => (at, card.y + card.height - 1),
        Side::Left => (card.x, at),
        Side::Right => (card.x + card.width - 1, at),
    }
}

/// The glyph that joins `joint` to a `border` cell. A double border has no
/// glyph with a heavy line, so a light one reaches out of it.
fn glyph(border: &str, joint: Joint) -> Option<&'static str> {
    let heavy = joint.rank != Rank::Plain;
    let pick = |light, strong| Some(if heavy { strong } else { light });
    match (border, joint.side) {
        ("─" | "╌", Side::Above) => pick("┴", "┸"),
        // A folder's line is low in its cell, beside the tab.
        ("▁", Side::Above) => pick("│", "┃"),
        ("─" | "╌", Side::Below) => pick("┬", "┰"),
        ("│" | "┆", Side::Left) => pick("┤", "┥"),
        ("│" | "┆", Side::Right) => pick("├", "┝"),
        ("═", Side::Above) => Some("╧"),
        ("═", Side::Below) => Some("╤"),
        ("║", Side::Left) => Some("╢"),
        ("║", Side::Right) => Some("╟"),
        _ => None,
    }
}

#[cfg(test)]
#[path = "card_joints_tests.rs"]
mod tests;
