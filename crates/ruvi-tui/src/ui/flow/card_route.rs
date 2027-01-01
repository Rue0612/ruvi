//! Lines between two cards that are not the middle one, such as a goal and its
//! teams. Such a line never runs behind a card or along another line, which
//! would read as one line. It takes the usual path when that one is so, and
//! else goes round through the gaps. A line that would cross another card's,
//! or only fits a long way round, is left out until the cursor is on one of
//! its cards.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::mem;

use ruvi_core::flow::map::MapBox;

use crate::ui::grid::Color;

use super::card_joints::Side;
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
const MOST_LOOKS: usize = 100_000;
/// The same for all the searches of a map together: a map of hundreds of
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

/// The least a way from `card` to `at` costs.
fn gap(card: &MapBox, (x, y): At) -> usize {
    let off = |start: usize, long: usize, at: usize| {
        start
            .saturating_sub(at)
            .max(at.saturating_sub(start + long))
    };
    off(card.x, card.width, x) * COSTS.0 + off(card.y, card.height, y) * COSTS.1
}

/// What a search finds in a cell. It is worked out once: a search comes to
/// the same cell many times.
#[derive(Clone, Copy, Default)]
struct Cell {
    /// Whether no path may go through it.
    shut: bool,
    /// Whether it has a line from the same card, which a path may share.
    own: bool,
    /// The arms of another card's line there, or none.
    taken: u8,
}

/// The part of the map a search covers, and what is in each of its cells.
struct Window<'a> {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    cells: Vec<Cell>,
    /// Whether no other card's line with a style may be crossed.
    apart: bool,
    /// The two cards, and the longest a line between them may be when it has
    /// to keep apart. No search goes where every way is longer.
    ends: (&'a MapBox, &'a MapBox),
    longest: usize,
}

impl Window<'_> {
    fn index(&self, (x, y): At) -> Option<usize> {
        let (x, y) = (x.checked_sub(self.left)?, y.checked_sub(self.top)?);
        (x < self.width && y < self.height).then(|| y * self.width + x)
    }

    /// The cell at `at`, when a path may go through it.
    fn open(&self, at: At) -> Option<Cell> {
        let cell = self.cells[self.index(at)?];
        (!cell.shut && !self.is_far(at)).then_some(cell)
    }

    /// Shuts the cells of `card`.
    fn shut(&mut self, card: &MapBox) {
        let (right, bottom) = (self.left + self.width, self.top + self.height);
        for y in card.y.max(self.top)..(card.y + card.height).min(bottom) {
            for x in card.x.max(self.left)..(card.x + card.width).min(right) {
                self.cells[(y - self.top) * self.width + x - self.left].shut = true;
            }
        }
    }

    /// Puts in the cells what is drawn there. `own` are those of lines from
    /// the same card.
    fn put(&mut self, lines: &BTreeMap<At, Pipe>, own: &BTreeSet<At>) {
        for x in self.left..self.left + self.width {
            let column = (x, self.top)..(x, self.top + self.height);
            for (&at, line) in lines.range(column) {
                let Some(i) = self.index(at) else { continue };
                let own = own.contains(&at);
                let cell = &mut self.cells[i];
                cell.own = own;
                cell.shut |= self.apart && !own && line.rank != Rank::Plain;
                // A path may run along its own, not along what that covers.
                cell.taken = line.under | if own { 0 } else { line.arms };
            }
        }
    }

    /// Whether every line through `at` would be too long.
    fn is_far(&self, at: At) -> bool {
        self.apart && gap(self.ends.0, at) + gap(self.ends.1, at) > self.longest
    }
}

/// The cells where a line may leave or meet `card`, with the step out of it:
/// three over and under it and up to three by each side, so that several
/// lines need not cross.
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
    // By the sides, the rows of the card's text, clear of its top and bottom.
    let up = y - usize::from(y > card.y + 1);
    let down = y + usize::from(y + 2 < card.y + card.height);
    let other = |row: usize| (row != y).then_some(row);
    let rows = [Some(y), other(up), other(down)].into_iter().flatten();
    let sides = rows.flat_map(move |row| {
        let left = x.checked_sub(1).map(|left| ((left, row), 2, Side::Left));
        left.into_iter()
            .chain([((x + card.width, row), 3, Side::Right)])
    });
    above.chain(below).chain(sides)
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

/// The cheapest path between two cards in `window`, with at most `left`
/// looks, which goes down by those it took.
fn search(window: &Window<'_>, from: &MapBox, to: &MapBox, left: &mut usize) -> Option<Path> {
    let states = window.cells.len() * STEPS.len();
    let mut cost = vec![usize::MAX; states];
    let mut came: Vec<Option<(At, usize)>> = vec![None; states];
    let state = |at: At, step: usize| window.index(at).map(|i| i * STEPS.len() + step);
    let mut next = BinaryHeap::new();
    // Of two ways that cost the same, the one under the cards and from the
    // middle of a side.
    for (at, step, side) in doors(from) {
        if let Some(s) = state(at, step).filter(|_| window.open(at).is_some()) {
            let middle = from.x + from.width / 2;
            let up_or_down = matches!(side, Side::Above | Side::Below);
            let off = usize::from(up_or_down && at.0 != middle);
            let spent = usize::from(side == Side::Above) + off;
            cost[s] = spent;
            next.push(Reverse((spent, at, step)));
        }
    }
    let into: Vec<_> = doors(to).collect();
    let mut looks = 0;
    while let Some(Reverse((spent, at, step))) = next.pop() {
        looks += 1;
        if looks > MOST_LOOKS || *left == 0 {
            break;
        }
        *left -= 1;
        if state(at, step).is_none_or(|s| cost[s] < spent) {
            continue;
        }
        let taken = window.index(at).map_or(0, |i| window.cells[i].taken);
        let crosses = |step: usize| taken & (STEPS[step].2 | STEPS[step].3) == 0;
        // The way into a card is against the way out of its side.
        let door = into
            .iter()
            .find(|&&(d, out, _)| d == at && STEPS[out].2 == STEPS[step].3);
        if let Some(&(_, _, enters)) = door.filter(|_| crosses(step)) {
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
            if STEPS[turn].2 == STEPS[step].3 || (taken != 0 && (turn != step || !crosses(step))) {
                continue;
            }
            let (Some(x), Some(y)) = (at.0.checked_add_signed(dx), at.1.checked_add_signed(dy))
            else {
                continue;
            };
            let (Some(s), Some(cell)) = (state((x, y), turn), window.open((x, y))) else {
                continue;
            };
            let across = if dy == 0 { COSTS.0 } else { COSTS.1 };
            let mut new = spent + if cell.own { 1 } else { across };
            new += if cell.taken == 0 { 0 } else { CROSSING };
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
        path.iter().all(|(&(x, y), pipe)| {
            let inside = |b: &&MapBox| {
                (b.x..b.x + b.width).contains(&x) && (b.y..b.y + b.height).contains(&y)
            };
            if let Some(card) = self.boxes.iter().find(inside) {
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
        let mut window = Window {
            left,
            top,
            width,
            height,
            cells: vec![Cell::default(); width * height],
            apart,
            ends: (from, to),
            longest: self.longest(direct(from, to)),
        };
        for card in self.boxes {
            window.shut(card);
        }
        window.put(&self.cells, own);
        let path = search(&window, from, to, &mut looks);
        self.looks = looks;
        path
    }
}

#[cfg(test)]
#[path = "card_route_tests.rs"]
mod tests;
