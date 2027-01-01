//! Lines between two cards that are not the middle one, such as a goal and its
//! teams. Such a line never runs behind a card or along another line, which
//! would read as one line. It takes the usual path when that one is so, and
//! else goes round through the gaps. A line that would cross another card's,
//! or only fits a long way round, is left out until the cursor is on one of
//! its cards.

use std::collections::{BTreeMap, BTreeSet};
use std::mem;

use ruvi_core::flow::map::MapBox;

use crate::ui::grid::Color;

use super::card_joints::Side;
use super::card_links::{Pipe, Pipes, Rank, covers};
use super::card_search::{CORNER, Window, search};
use super::map::{PIPE_DOWN, PIPE_LEFT, PIPE_RIGHT, PIPE_UP};

pub(super) type At = (usize, usize);

/// What a cell costs across and down. Rows are about twice as tall as
/// columns are wide.
pub(super) const COSTS: (usize, usize) = (2, 4);
/// Most cells all the searches of a map look at together: a map of hundreds of
/// linked cards would else hold the editor for seconds. Links after that
/// take the usual path when nothing is in its way, and else are left out.
pub(super) const ALL_LOOKS: usize = 1_000_000;
/// Cells of a window that are as much work to set up as one look.
const CELLS_A_LOOK: usize = 16;
/// How far round its two cards a path may go, in columns and rows.
const MARGIN: At = (40, 12);

/// What `cells` cost to read: their length, and their corners.
fn length(cells: impl Iterator<Item = u8>) -> usize {
    let across = PIPE_LEFT | PIPE_RIGHT;
    let down = PIPE_UP | PIPE_DOWN;
    cells
        .map(|arms| match (arms & across != 0, arms & down != 0) {
            (true, true) => COSTS.0 + CORNER,
            (false, true) => COSTS.1,
            _ => COSTS.0,
        })
        .sum()
}

/// What the way between two cards would cost with nothing around them.
fn direct(a: &MapBox, b: &MapBox) -> usize {
    let gap = |a: usize, long: usize, b: usize, wide: usize| {
        b.saturating_sub(a + long).max(a.saturating_sub(b + wide))
    };
    gap(a.x, a.width, b.x, b.width) * COSTS.0 + gap(a.y, a.height, b.y, b.height) * COSTS.1
}

/// A path from `from` to `to`: the arms of each of its cells, and the sides
/// it leaves and meets the cards by.
pub(super) struct Path {
    pub(super) cells: Vec<(At, u8)>,
    /// The side and the column or row there.
    pub(super) leaves: (Side, usize),
    pub(super) enters: (Side, usize),
}

impl Pipes<'_> {
    /// The longest a line may be that is `straight` with nothing in its way.
    fn longest(&self, straight: usize) -> usize {
        straight * 3 / 2 + self.detour * COSTS.0
    }

    /// Draws one link from a card to another beside the middle. `own` has the
    /// cells of those drawn before it from the same card. With `apart`, draws
    /// it only if it crosses no other card's line and takes no long way
    /// round. Says how much longer than straight it is, if it drew it.
    pub(super) fn route(
        &mut self,
        (from, to, color): (&MapBox, &MapBox, Color),
        (own, apart): (&mut BTreeSet<At>, bool),
    ) -> Option<usize> {
        let lines = mem::take(&mut self.cells);
        let joints = mem::take(&mut self.joints);
        self.link(from, to, Rank::BetweenCards, color);
        let usual = mem::replace(&mut self.cells, lines);
        let mut usual_joints = mem::replace(&mut self.joints, joints);
        let straight = direct(from, to);
        if !self.is_clean(&usual, (from, to), (own, apart)) {
            if let Some(path) = self.around(from, to, (own, apart)) {
                let cost = length(path.cells.iter().map(|c| c.1));
                if apart && cost > self.longest(straight) {
                    return None;
                }
                self.follow(&path, (from, to), color, own);
                return Some(cost.saturating_sub(straight));
            }
            if apart {
                return None;
            }
        }
        let cost = length(usual.values().map(|p| p.arms));
        for (at, pipe) in usual {
            self.add(at, pipe);
            own.insert(at);
        }
        usual_joints.end_all(to);
        self.joints.merge(&usual_joints);
        Some(cost.saturating_sub(straight))
    }

    /// Draws `path` between its two cards.
    fn follow(
        &mut self,
        path: &Path,
        (from, to): (&MapBox, &MapBox),
        color: Color,
        own: &mut BTreeSet<At>,
    ) {
        let rank = Rank::BetweenCards;
        for &(at, arms) in &path.cells {
            self.add(
                at,
                Pipe {
                    rank,
                    arms,
                    color,
                    under: 0,
                },
            );
            own.insert(at);
        }
        for (card, (side, at)) in [(from, path.leaves), (to, path.enters)] {
            self.joints.add(card, at, side, rank, color);
        }
        let (side, at) = path.enters;
        self.joints.end(to, at, side);
    }

    /// Whether `path` runs behind no card but its two, and along no line but
    /// those of `own`.
    fn is_clean(
        &self,
        path: &BTreeMap<At, Pipe>,
        (from, to): (&MapBox, &MapBox),
        (own, apart): (&BTreeSet<At>, bool),
    ) -> bool {
        let (Some((&(left, _), _)), Some((&(right, _), _))) =
            (path.first_key_value(), path.last_key_value())
        else {
            return true;
        };
        let top = path.keys().map(|at| at.1).min().unwrap_or(0);
        let bottom = path.keys().map(|at| at.1).max().unwrap_or(0);
        // A map has hundreds of cards, and a line comes near a few.
        let near: Vec<&MapBox> = self
            .boxes
            .iter()
            .filter(|b| covers(b, (left, right), (top, bottom)))
            .collect();
        path.iter().all(|(&(x, y), pipe)| {
            let inside = |b: &&&MapBox| {
                (b.x..b.x + b.width).contains(&x) && (b.y..b.y + b.height).contains(&y)
            };
            if let Some(card) = near.iter().find(inside) {
                return card.id == from.id || card.id == to.id;
            }
            let Some(other) = self.cells.get(&(x, y)) else {
                return true;
            };
            if own.contains(&(x, y)) {
                return other.under & pipe.arms == 0;
            }
            let crossable = !apart || other.rank == Rank::Plain;
            (other.arms | other.under) & pipe.arms == 0 && crossable
        })
    }

    /// A path through the gaps from `from` to `to`.
    fn around(
        &mut self,
        from: &MapBox,
        to: &MapBox,
        (own, apart): (&BTreeSet<At>, bool),
    ) -> Option<Path> {
        let left = from.x.min(to.x).saturating_sub(MARGIN.0);
        let top = from.y.min(to.y).saturating_sub(MARGIN.1);
        let right = (from.x + from.width).max(to.x + to.width) + MARGIN.0;
        let bottom = (from.y + from.height).max(to.y + to.height) + MARGIN.1;
        let (right, bottom) = (right.min(self.size.0), bottom.min(self.size.1));
        let (width, height) = (right.saturating_sub(left), bottom.saturating_sub(top));
        let setup = width * height / CELLS_A_LOOK;
        let Some(mut looks) = self.looks.checked_sub(setup) else {
            self.looks = 0;
            return None;
        };
        let mut window = Window::new((left, top), (width, height));
        for card in self.boxes {
            window.shut(card);
        }
        window.put(&self.cells, own, apart);
        if apart {
            window.shut_far((from, to), self.longest(direct(from, to)));
        }
        let path = search(&mut window, from, to, &mut looks);
        self.looks = looks;
        path
    }
}

#[cfg(test)]
#[path = "card_route_tests.rs"]
mod tests;
