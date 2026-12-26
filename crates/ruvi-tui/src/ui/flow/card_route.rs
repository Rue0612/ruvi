//! Lines between two cards that are not the middle one, such as a goal and its
//! teams. Such a line never runs behind a card or along another line, which
//! would read as one line. It takes the usual path when that one is so, and
//! else goes round through the gaps. The lines of one card are all left out
//! when one of them would cross another card's, until the cursor is on one of
//! their cards.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::mem;

use ruvi_core::flow::map::MapBox;

use crate::ui::grid::Color;

use super::card_joints::{Joints, Side};
use super::card_links::{Pipe, Pipes, Rank};
use super::map::{PIPE_DOWN, PIPE_LEFT, PIPE_RIGHT, PIPE_UP};

type At = (usize, usize);

/// The steps of a path: their offset, the arm they leave a cell by and the
/// one they enter the next by.
const STEPS: [(isize, isize, u8, u8); 4] = [
    (0, -1, PIPE_UP, PIPE_DOWN),
    (0, 1, PIPE_DOWN, PIPE_UP),
    (-1, 0, PIPE_LEFT, PIPE_RIGHT),
    (1, 0, PIPE_RIGHT, PIPE_LEFT),
];
/// What a cell costs across and down. Rows are about twice as tall as
/// columns are wide.
const COSTS: (usize, usize) = (2, 4);
/// What a corner and a crossing cost on top, so that a path has few of them.
const CORNER: usize = 10;
const CROSSING: usize = 12;
/// Most cells a search looks at, so that a crowded map still draws at once.
/// A line that would take more is as one with no way through.
static MOST_LOOKS: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| std::env::var("LOOKS").map_or(100_000, |n| n.parse().unwrap()));
/// How far round its two cards a path may go, in columns and rows.
const MARGIN: At = (40, 12);

/// The part of the map a search covers, and what is in each of its cells.
struct Window<'a> {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    card: Vec<bool>,
    lines: &'a BTreeMap<At, Pipe>,
    /// Cells of lines from the same card, which a path may share.
    own: &'a BTreeSet<At>,
    /// Whether no other card's line with a style may be crossed.
    apart: bool,
}

impl Window<'_> {
    fn index(&self, (x, y): At) -> Option<usize> {
        let (x, y) = (x.checked_sub(self.left)?, y.checked_sub(self.top)?);
        (x < self.width && y < self.height).then(|| y * self.width + x)
    }

    fn open(&self, at: At) -> bool {
        let styled = |pipe: &Pipe| pipe.rank != Rank::Plain;
        let shut = self.apart && !self.own.contains(&at) && self.lines.get(&at).is_some_and(styled);
        !shut && self.index(at).is_some_and(|i| !self.card[i])
    }

    /// The arms of another card's line at `at`.
    fn taken(&self, at: At) -> Option<u8> {
        let line = self.lines.get(&at).filter(|_| !self.own.contains(&at));
        line.map(|pipe| pipe.arms)
    }
}

/// The cells where a line may leave or meet `card`, with the step out of it:
/// three over and under it, so that several lines need not cross, and one
/// beside each end.
fn doors(card: &MapBox) -> impl Iterator<Item = (At, usize, Side)> {
    let sixth = card.width / 6;
    let across = [card.width / 2, sixth, card.width.saturating_sub(sixth + 1)];
    let (x, y) = (card.x, card.middle_row());
    let over = card.y.checked_sub(1);
    let under = card.y + card.height;
    let above = across.into_iter().filter_map(move |dx| {
        let row = over?;
        Some(((x + dx, row), 0, Side::Above))
    });
    let below = across
        .into_iter()
        .map(move |dx| ((x + dx, under), 1, Side::Below));
    let left = x.checked_sub(1).map(|left| ((left, y), 2, Side::Left));
    let right = Some(((x + card.width, y), 3, Side::Right));
    above.chain(below).chain(left).chain(right)
}

/// Where along its side a line meets a card, from the cell outside it.
const fn along((x, y): At, side: Side) -> usize {
    match side {
        Side::Above | Side::Below => x,
        Side::Left | Side::Right => y,
    }
}

/// A path from `from` to `to`: the arms of each of its cells, and the sides
/// it leaves and meets the cards by.
struct Path {
    cells: Vec<(At, u8)>,
    /// The side and the column or row there.
    leaves: (Side, usize),
    enters: (Side, usize),
}

/// The cheapest path between two cards in `window`.
fn search(window: &Window<'_>, from: &MapBox, to: &MapBox) -> Option<Path> {
    let states = window.card.len() * STEPS.len();
    let mut cost = vec![usize::MAX; states];
    let mut came: Vec<Option<(At, usize)>> = vec![None; states];
    let state = |at: At, step: usize| window.index(at).map(|i| i * STEPS.len() + step);
    let mut next = BinaryHeap::new();
    // Of two ways that cost the same, the one under the cards and from the
    // middle of a side.
    for (at, step, side) in doors(from) {
        if let Some(s) = state(at, step).filter(|_| window.open(at)) {
            let middle = from.x + from.width / 2;
            let up_or_down = matches!(side, Side::Above | Side::Below);
            let off = usize::from(up_or_down && at.0 != middle);
            let spent = usize::from(side == Side::Above) + off;
            cost[s] = spent;
            next.push(Reverse((spent, at, step)));
        }
    }
    let mut looks = 0;
    while let Some(Reverse((spent, at, step))) = next.pop() {
        looks += 1;
        if looks > *MOST_LOOKS {
            break;
        }
        if state(at, step).is_none_or(|s| cost[s] < spent) {
            continue;
        }
        let taken = window.taken(at);
        let crosses = |step: usize| taken.is_none_or(|a| a & (STEPS[step].2 | STEPS[step].3) == 0);
        // The way into a card is against the way out of its side.
        let door = doors(to).find(|&(d, out, _)| d == at && STEPS[out].2 == STEPS[step].3);
        if let Some((_, _, enters)) = door.filter(|_| crosses(step)) {
            let mut cells = vec![(at, STEPS[step].2 | STEPS[step].3)];
            let mut back = (at, step);
            while let Some(before) = state(back.0, back.1).and_then(|s| came[s]) {
                cells.push((before.0, STEPS[back.1].2 | STEPS[before.1].3));
                back = before;
            }
            let (_, _, leaves) = doors(from).find(|&(d, out, _)| (d, out) == back)?;
            let leaves = (leaves, along(back.0, leaves));
            let enters = (enters, along(at, enters));
            return Some(Path {
                cells,
                leaves,
                enters,
            });
        }
        for (turn, &(dx, dy, ..)) in STEPS.iter().enumerate() {
            // Never back, and over another line only straight across it.
            if STEPS[turn].2 == STEPS[step].3
                || (taken.is_some() && (turn != step || !crosses(step)))
            {
                continue;
            }
            let (Some(x), Some(y)) = (at.0.checked_add_signed(dx), at.1.checked_add_signed(dy))
            else {
                continue;
            };
            let Some(s) = state((x, y), turn).filter(|_| window.open((x, y))) else {
                continue;
            };
            let near = window.own.contains(&(x, y));
            let across = if dy == 0 { COSTS.0 } else { COSTS.1 };
            let mut new = spent + if near { 1 } else { across };
            new += if window.taken((x, y)).is_some() {
                CROSSING
            } else {
                0
            };
            new += if turn == step { 0 } else { CORNER };
            if new < cost[s] {
                cost[s] = new;
                came[s] = Some((at, step));
                next.push(Reverse((new, (x, y), turn)));
            }
        }
    }
    None
}

impl Pipes<'_> {
    /// Draws every group that can keep apart, those that could not first in
    /// up to `TRIES` more tries. Says which were left out in the best one.
    pub(super) fn groups(&mut self, groups: &[&[(&MapBox, &MapBox, Color)]]) -> Vec<usize> {
        let tries = std::env::var("TRIES").map_or(3, |n| n.parse().unwrap());
        let clean = (self.cells.clone(), self.joints.clone());
        let mut order: Vec<usize> = (0..groups.len()).collect();
        let mut best: Option<(Vec<usize>, BTreeMap<At, Pipe>, Joints)> = None;
        for _ in 0..=tries {
            (self.cells, self.joints) = clean.clone();
            let failed: Vec<usize> = order.iter().copied().filter(|&at| !self.group(groups[at], true)).collect();
            order.sort_by_key(|at| !failed.contains(at));
            if best.as_ref().is_none_or(|b| failed.len() < b.0.len()) {
                best = Some((failed, mem::take(&mut self.cells), mem::take(&mut self.joints)));
            }
            if best.as_ref().is_some_and(|b| b.0.is_empty()) { break; }
        }
        let Some((failed, cells, joints)) = best else { return Vec::new() };
        (self.cells, self.joints) = (cells, joints);
        failed
    }

    /// Draws the links from one card to others beside the middle. With
    /// `apart`, draws all of them only if none crosses another card's line,
    /// and says whether it did.
    pub(super) fn group(&mut self, links: &[(&MapBox, &MapBox, Color)], apart: bool) -> bool {
        let before = apart.then(|| (self.cells.clone(), self.joints.clone()));
        let mut own = BTreeSet::new();
        let all = links
            .iter()
            .all(|&(from, to, color)| self.route(from, to, color, (&mut own, apart)));
        if !all && let Some((cells, joints)) = before {
            (self.cells, self.joints) = (cells, joints);
        }
        all
    }

    /// Draws one link of a group. `own` has the cells of those drawn before
    /// it. Says whether it could; without `apart` it always does.
    fn route(
        &mut self,
        from: &MapBox,
        to: &MapBox,
        color: Color,
        (own, apart): (&mut BTreeSet<At>, bool),
    ) -> bool {
        let lines = mem::take(&mut self.cells);
        let joints = mem::take(&mut self.joints);
        self.link(from, to, Rank::BetweenCards, color);
        let usual = mem::replace(&mut self.cells, lines);
        let usual_joints = mem::replace(&mut self.joints, joints);
        if !self.is_clean(&usual, (from, to), (own, apart)) {
            if let Some(path) = self.around(from, to, (own, apart)) {
                self.follow(&path, (from, to), color, own);
                return true;
            }
            if apart {
                return false;
            }
        }
        for (at, pipe) in usual {
            self.add(at, pipe);
            own.insert(at);
        }
        self.joints.merge(&usual_joints);
        true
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
            self.add(at, Pipe { rank, arms, color });
            own.insert(at);
        }
        for (card, (side, at)) in [(from, path.leaves), (to, path.enters)] {
            self.joints.add(card, at, side, rank, color);
        }
    }

    /// Whether `path` runs behind no card but its two, and along no line but
    /// those of `own`.
    fn is_clean(
        &self,
        path: &BTreeMap<At, Pipe>,
        (from, to): (&MapBox, &MapBox),
        (own, apart): (&BTreeSet<At>, bool),
    ) -> bool {
        path.iter().all(|(&(x, y), pipe)| {
            let inside = |b: &&MapBox| {
                (b.x..b.x + b.width).contains(&x) && (b.y..b.y + b.height).contains(&y)
            };
            if let Some(card) = self.boxes.iter().find(inside) {
                return card.id == from.id || card.id == to.id;
            }
            let other = self.cells.get(&(x, y)).filter(|_| !own.contains(&(x, y)));
            let crossable = |other: &Pipe| !apart || other.rank == Rank::Plain;
            other.is_none_or(|other| other.arms & pipe.arms == 0 && crossable(other))
        })
    }

    /// A path through the gaps from `from` to `to`.
    fn around(
        &self,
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
        let mut card = vec![false; width * height];
        for b in self.boxes {
            for y in b.y.max(top)..(b.y + b.height).min(bottom) {
                for x in b.x.max(left)..(b.x + b.width).min(right) {
                    card[(y - top) * width + x - left] = true;
                }
            }
        }
        let window = Window {
            left,
            top,
            width,
            height,
            card,
            lines: &self.cells,
            own,
            apart,
        };
        search(&window, from, to)
    }
}

#[cfg(test)]
#[path = "card_route_tests.rs"]
mod tests;
