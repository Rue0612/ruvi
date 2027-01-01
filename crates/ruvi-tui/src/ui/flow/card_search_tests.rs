use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::ui::grid::Color;

use super::*;

/// A card of `size` at `at`.
fn card((x, y): At, (width, height): (usize, usize)) -> MapBox {
    MapBox {
        id: format!("{x},{y}"),
        title: String::new(),
        note: Vec::new(),
        mark: None,
        style: ruvi_core::flow::FlowStyle::Default,
        body: Vec::new(),
        row_end: None,
        kind: ruvi_core::flow::map::MapBoxKind::More,
        x,
        y,
        width,
        height,
        selected: false,
        dimmed: false,
        is_label: false,
        card: None,
    }
}

/// Numbers that look random and are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap() % most
    }
}

/// The same search with a heap, as it is in books: the next way is the
/// cheapest one, then the first by column, row and step. Gives the cells of
/// the path and the looks it took.
fn by_the_book(window: &Window, from: &MapBox, to: &MapBox) -> (Option<Vec<(At, u8)>>, usize) {
    let mut found = BTreeMap::new();
    let mut next = BinaryHeap::new();
    let open = |at: At| {
        let cell = window.cells[window.index(at)?];
        (cell & SHUT == 0).then_some(cell)
    };
    for (at, step, side) in doors(from) {
        if open(at).is_some() {
            let middle = from.x + from.width / 2;
            let off = matches!(side, Side::Above | Side::Below) && at.0 != middle;
            let cost = usize::from(side == Side::Above) + usize::from(off);
            found.insert((at, step), (cost, None));
            next.push(Reverse((cost, at, step)));
        }
    }
    let mut looks = 0;
    while let Some(Reverse((cost, at, step))) = next.pop() {
        looks += 1;
        if found[&(at, step)].0 < cost {
            continue;
        }
        let taken = open(at).unwrap() & ARMS;
        let is_door = |(door, out, _): (At, usize, Side)| door == at && out == step ^ 1;
        if doors(to).any(is_door) && crosses(taken, step) {
            let mut cells = vec![(at, STEPS[step].0 | STEPS[step].1)];
            let mut back = (at, step);
            while let Some(before) = found[&back].1 {
                let (at, step): (At, usize) = before;
                cells.push((at, STEPS[back.1].0 | STEPS[step].1));
                back = before;
            }
            return (Some(cells), looks);
        }
        for turn in (0..STEPS.len()).filter(|turn| *turn != step ^ 1) {
            if taken != 0 && (turn != step || !crosses(taken, step)) {
                continue;
            }
            let (x, y) = at;
            let beside = match turn {
                0 => y.checked_sub(1).map(|y| (x, y)),
                1 => Some((x, y + 1)),
                2 => x.checked_sub(1).map(|x| (x, y)),
                _ => Some((x + 1, y)),
            };
            let Some((to, cell)) = beside.and_then(|to| Some((to, open(to)?))) else {
                continue;
            };
            let along = if turn < 2 { COSTS.1 } else { COSTS.0 };
            let along = if cell & OWN == 0 { along } else { 1 };
            let over = if cell & ARMS == 0 { 0 } else { CROSSING };
            let new = cost + along + over + if turn == step { 0 } else { CORNER };
            if found.get(&(to, turn)).is_none_or(|way| new < way.0) {
                found.insert((to, turn), (new, Some((at, step))));
                next.push(Reverse((new, to, turn)));
            }
        }
    }
    (None, looks)
}

/// A crowded part of a map, with cards, and lines of other cards and of the
/// same one.
fn crowded(numbers: &mut Numbers, ends: (&MapBox, &MapBox)) -> Window {
    const SIZE: (usize, usize) = (40, 30);
    let mut window = Window::new((2, 1), SIZE);
    window.shut(ends.0);
    window.shut(ends.1);
    for _ in 0..numbers.below(8) {
        let at = (numbers.below(SIZE.0), numbers.below(SIZE.1));
        window.shut(&card(at, (1 + numbers.below(9), 1 + numbers.below(4))));
    }
    let (mut lines, mut own) = (BTreeMap::new(), BTreeSet::new());
    for _ in 0..numbers.below(200) {
        let at = (numbers.below(SIZE.0 + 4), numbers.below(SIZE.1 + 4));
        let arms = [PIPE_UP | PIPE_DOWN, PIPE_LEFT | PIPE_RIGHT, ARMS][numbers.below(3)];
        let rank = [Rank::Plain, Rank::BetweenCards][numbers.below(2)];
        let (color, under) = (Color::Reset, 0);
        lines.insert(
            at,
            Pipe {
                rank,
                arms,
                color,
                under,
            },
        );
        if numbers.below(3) == 0 {
            own.insert(at);
        }
    }
    window.put(&lines, &own, numbers.below(2) == 0);
    if numbers.below(3) == 0 {
        window.shut_far(ends, 60);
    }
    window
}

#[test]
fn the_search_finds_the_same_path_as_one_by_the_book() {
    let mut numbers = Numbers(7);
    let (mut paths, mut dead_ends) = (0, 0);
    for map in 0..400 {
        let from = card((3 + numbers.below(10), 2 + numbers.below(20)), (7, 3));
        let to = card((20 + numbers.below(15), 2 + numbers.below(20)), (6, 2));
        let mut window = crowded(&mut numbers, (&from, &to));
        let (book, book_looks) = by_the_book(&window, &from, &to);
        let mut left = MOST_LOOKS;
        let path = search(&mut window, &from, &to, &mut left);
        assert_eq!(path.map(|path| path.cells), book, "map {map}");
        assert_eq!(MOST_LOOKS - left, book_looks, "looks of map {map}");
        if book.is_some() {
            paths += 1;
        } else {
            dead_ends += 1;
        }
    }
    assert!(paths > 50 && dead_ends > 20, "{paths} and {dead_ends}");
}

#[test]
fn a_search_stops_when_no_looks_are_left() {
    let (from, to) = (card((3, 3), (7, 3)), card((30, 20), (7, 3)));
    let mut window = Window::new((0, 0), (40, 30));
    window.shut(&from);
    window.shut(&to);
    let mut left = 10;
    assert!(search(&mut window, &from, &to, &mut left).is_none());
    assert_eq!(left, 0);
}

#[test]
fn cells_where_every_line_is_too_long_are_shut() {
    let (from, to) = (card((10, 10), (4, 2)), card((20, 10), (4, 2)));
    let mut window = Window::new((0, 0), (40, 30));
    window.shut_far((&from, &to), 20);
    let is_open = |at: At| window.cells[window.index(at).unwrap()] & SHUT == 0;
    // Between the two, with six columns from one to the other.
    assert!(is_open((17, 10)));
    assert!(is_open((17, 9)) && !is_open((17, 8)));
    assert!(is_open((24, 10)) && !is_open((25, 10)));
}
