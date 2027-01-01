//! The search for the way of a line through the gaps of a map. A crowded map
//! takes hundreds of thousands of looks each time it changes, so what a look
//! reads is small and close together: a byte for what is in a cell, a number
//! for the cheapest way to it, and a list for each cost instead of a heap.

use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::flow::map::MapBox;

use super::card_joints::Side;
use super::card_links::{Pipe, Rank};
use super::card_route::{At, COSTS, Path};
use super::map::{PIPE_DOWN, PIPE_LEFT, PIPE_RIGHT, PIPE_UP};

/// The steps of a path: the arm they leave a cell by and the one they enter
/// the next by.
const STEPS: [(u8, u8); 4] = [
    (PIPE_UP, PIPE_DOWN),
    (PIPE_DOWN, PIPE_UP),
    (PIPE_LEFT, PIPE_RIGHT),
    (PIPE_RIGHT, PIPE_LEFT),
];
/// What a corner and a crossing cost on top, so that a path has few of them.
pub(super) const CORNER: usize = 10;
const CROSSING: usize = 12;
/// One more than the most a step costs, and a power of two: the lists of two
/// costs that wait at the same time are never the same one.
const LISTS: usize = 32;
const _: () = assert!(COSTS.1 + CORNER + CROSSING < LISTS);
/// Most cells a search looks at, so that a crowded map still draws at once.
/// A line that would take more is as one with no way through.
const MOST_LOOKS: usize = 100_000;

/// The bits of a cell over the four arms of another card's line there: no
/// path may go through it, it has a line from the same card, which a path may
/// share, and a line may meet the card it goes to from there.
const ARMS: u8 = PIPE_UP | PIPE_DOWN | PIPE_LEFT | PIPE_RIGHT;
const SHUT: u8 = 1 << 4;
const OWN: u8 = 1 << 5;
const DOOR: u8 = 1 << 6;

/// The cheapest way to a cell by one step, in one number: what it costs, and
/// in its last [`BEFORE_BITS`] the step before that one.
#[derive(Clone, Copy)]
struct Way(usize);

const BEFORE_BITS: usize = 3;
/// In place of the step before the first one.
const FIRST: usize = STEPS.len();
const _: () = assert!(FIRST < 1 << BEFORE_BITS);
const NO_WAY: Way = Way(usize::MAX);

impl Way {
    const fn new(cost: usize, before: usize) -> Self {
        Self(cost << BEFORE_BITS | before)
    }

    const fn cost(self) -> usize {
        self.0 >> BEFORE_BITS
    }

    const fn before(self) -> usize {
        self.0 & ((1 << BEFORE_BITS) - 1)
    }
}

/// The part of the map a search covers, and what is in each of its cells,
/// column by column. There is a shut cell at each of its ends, so that no
/// step goes out of it.
pub(super) struct Window {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    cells: Vec<u8>,
}

impl Window {
    pub(super) fn new((left, top): At, (width, height): (usize, usize)) -> Self {
        let mut cells = vec![SHUT; (width + 2) * (height + 2)];
        for column in cells.chunks_exact_mut(height + 2).skip(1).take(width) {
            column[1..=height].fill(0);
        }
        Self {
            left,
            top,
            width,
            height,
            cells,
        }
    }

    /// How far apart two cells beside each other in a row are.
    const fn column(&self) -> usize {
        self.height + 2
    }

    fn index(&self, (x, y): At) -> Option<usize> {
        let (x, y) = (x.checked_sub(self.left)?, y.checked_sub(self.top)?);
        (x < self.width && y < self.height).then(|| (x + 1) * self.column() + y + 1)
    }

    fn at(&self, cell: usize) -> At {
        let (x, y) = (cell / self.column(), cell % self.column());
        (self.left + x - 1, self.top + y - 1)
    }

    /// Shuts the cells of `card`.
    pub(super) fn shut(&mut self, card: &MapBox) {
        let (right, bottom) = (self.left + self.width, self.top + self.height);
        let (first, last) = (card.y.max(self.top), (card.y + card.height).min(bottom));
        for x in card.x.max(self.left)..(card.x + card.width).min(right) {
            let Some(from) = self.index((x, first)).filter(|_| first < last) else {
                return;
            };
            self.cells[from..from + last - first].fill(SHUT);
        }
    }

    /// Shuts the cells where every line between `ends` is longer than `most`.
    pub(super) fn shut_far(&mut self, ends: (&MapBox, &MapBox), most: usize) {
        let gap = |at: usize, (a, a_long): At, (b, b_long): At, cost: usize| {
            let off = |start: usize, long: usize| {
                let after = at.saturating_sub(start + long);
                start.saturating_sub(at).max(after)
            };
            (off(a, a_long) + off(b, b_long)) * cost
        };
        let (a, b) = ends;
        let rows: Vec<usize> = (self.top..self.top + self.height)
            .map(|y| gap(y, (a.y, a.height), (b.y, b.height), COSTS.1))
            .collect();
        let columns = self.cells.chunks_exact_mut(self.height + 2).skip(1);
        for (x, column) in (self.left..self.left + self.width).zip(columns) {
            let across = gap(x, (a.x, a.width), (b.x, b.width), COSTS.0);
            for (cell, down) in column[1..].iter_mut().zip(&rows) {
                if across + down > most {
                    *cell |= SHUT;
                }
            }
        }
    }

    /// Puts in the cells what is drawn there. `own` are those of lines from
    /// the same card. With `apart`, no other card's line with a style may be
    /// crossed.
    pub(super) fn put(&mut self, lines: &BTreeMap<At, Pipe>, own: &BTreeSet<At>, apart: bool) {
        for x in self.left..self.left + self.width {
            let column = (x, self.top)..(x, self.top + self.height);
            for (&at, line) in lines.range(column) {
                let Some(i) = self.index(at) else { continue };
                // A path may run along its own, not along what that covers.
                self.cells[i] |= if own.contains(&at) {
                    OWN | line.under
                } else if apart && line.rank != Rank::Plain {
                    SHUT
                } else {
                    line.under | line.arms
                };
            }
        }
    }

    /// How far the next cell by `step` is.
    const fn next(&self, cell: usize, step: usize) -> usize {
        match step {
            0 => cell - 1,
            1 => cell + 1,
            2 => cell - self.column(),
            _ => cell + self.column(),
        }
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

/// The ways found so far, by cell and the step into it, and those to go on
/// from: a list for each cost. Every step costs something, so nothing joins
/// the list that is being read.
struct Ways {
    found: Vec<Way>,
    lists: [Vec<usize>; LISTS],
    waiting: usize,
}

impl Ways {
    fn add(&mut self, to: usize, way: Way) {
        self.found[to] = way;
        self.lists[way.cost() % LISTS].push(to);
        self.waiting += 1;
    }
}

/// The cheapest path between two cards in `window`, with at most `left`
/// looks, which goes down by those it took. Of two that cost the same, it is
/// the one whose cells come first, from the left and then from the top.
pub(super) fn search(
    window: &mut Window,
    from: &MapBox,
    to: &MapBox,
    left: &mut usize,
) -> Option<Path> {
    let mut ways = Ways {
        found: vec![NO_WAY; window.cells.len() * STEPS.len()],
        lists: [const { Vec::new() }; LISTS],
        waiting: 0,
    };
    start(window, from, &mut ways);
    let into: Vec<_> = doors(to)
        .filter_map(|(at, step, side)| Some((window.index(at)?, step, side)))
        .collect();
    for &(cell, ..) in &into {
        window.cells[cell] |= DOOR;
    }
    let mut looks = MOST_LOOKS.min(*left);
    let most = looks;
    let mut end = None;
    let mut cost = 0;
    'all: while ways.waiting > 0 {
        let mut list = std::mem::take(&mut ways.lists[cost % LISTS]);
        ways.waiting -= list.len();
        list.sort_unstable();
        for &at in &list {
            if looks == 0 {
                break 'all;
            }
            looks -= 1;
            if ways.found[at].cost() < cost {
                continue;
            }
            let (cell, step) = (at / STEPS.len(), at % STEPS.len());
            if window.cells[cell] & DOOR != 0 {
                end = meets(window, &into, cell, step).map(|side| (at, side));
                if end.is_some() {
                    break 'all;
                }
            }
            go_on(window, &mut ways, (cell, step), cost);
        }
        list.clear();
        ways.lists[cost % LISTS] = list;
        cost += 1;
    }
    *left -= most - looks;
    let (at, enters) = end?;
    path_to(window, &ways, from, at, enters)
}

/// Starts at each door of `from`. Of two ways that cost the same, the one
/// under the cards and from the middle of a side.
fn start(window: &Window, from: &MapBox, ways: &mut Ways) {
    let middle = from.x + from.width / 2;
    for (at, step, side) in doors(from) {
        let open = window.index(at).filter(|i| window.cells[*i] & SHUT == 0);
        let Some(cell) = open else { continue };
        let up_or_down = matches!(side, Side::Above | Side::Below);
        let off = up_or_down && at.0 != middle;
        let cost = usize::from(side == Side::Above) + usize::from(off);
        ways.add(cell * STEPS.len() + step, Way::new(cost, FIRST));
    }
}

/// Whether a path may go `step` over the line in a cell: only straight across.
const fn crosses(taken: u8, step: usize) -> bool {
    taken & (STEPS[step].0 | STEPS[step].1) == 0
}

/// The side a path that comes by `step` into `cell` meets its card on: the
/// way into a card is against the way out of its side.
fn meets(window: &Window, into: &[(usize, usize, Side)], cell: usize, step: usize) -> Option<Side> {
    let door = into
        .iter()
        .find(|&&(door, out, _)| door == cell && STEPS[out].0 == STEPS[step].1);
    let &(_, _, side) = door?;
    crosses(window.cells[cell] & ARMS, step).then_some(side)
}

/// Goes on from `cell`, which a way of `cost` came to by `step`, to the cells
/// beside it.
fn go_on(window: &Window, ways: &mut Ways, (cell, step): (usize, usize), cost: usize) {
    let taken = window.cells[cell] & ARMS;
    for (turn, &(out, _)) in STEPS.iter().enumerate() {
        // Never back, and over another line only straight across it.
        let over = taken == 0 || (turn == step && crosses(taken, step));
        if out == STEPS[step].1 || !over {
            continue;
        }
        let next = window.next(cell, turn);
        let there = window.cells[next];
        if there & SHUT != 0 {
            continue;
        }
        let mut new = cost
            + match turn {
                _ if there & OWN != 0 => 1,
                0 | 1 => COSTS.1,
                _ => COSTS.0,
            };
        new += if there & ARMS == 0 { 0 } else { CROSSING };
        new += if turn == step { 0 } else { CORNER };
        let to = next * STEPS.len() + turn;
        if new < ways.found[to].cost() {
            ways.add(to, Way::new(new, step));
        }
    }
}

/// The path that came to `at`, a cell and the step into it, from a door of
/// `from`.
fn path_to(window: &Window, ways: &Ways, from: &MapBox, at: usize, enters: Side) -> Option<Path> {
    let (mut cell, mut step) = (at / STEPS.len(), at % STEPS.len());
    let end = window.at(cell);
    let mut cells = vec![(end, STEPS[step].0 | STEPS[step].1)];
    loop {
        let before = ways.found[cell * STEPS.len() + step].before();
        if before >= STEPS.len() {
            break;
        }
        // The step into a cell, turned round, goes back to the one before.
        cell = window.next(cell, step ^ 1);
        cells.push((window.at(cell), STEPS[step].0 | STEPS[before].1));
        step = before;
    }
    let first = window.at(cell);
    let (_, _, leaves) = doors(from).find(|&(at, out, _)| (at, out) == (first, step))?;
    Some(Path {
        cells,
        leaves: (leaves, along(first, leaves)),
        enters: (enters, along(end, enters)),
    })
}

#[cfg(test)]
#[path = "card_search_tests.rs"]
mod tests;
