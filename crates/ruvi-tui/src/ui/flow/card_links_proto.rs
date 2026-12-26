//! PROTOTYPE: the lines of a goal go round the cards, never along another
//! goal's line. When one of them can't, none is drawn until the cursor is on
//! the goal or one of its teams.
use super::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

type At = (usize, usize);
const DIRS: [(isize, isize, u8, u8); 4] = [
    (0, -1, PIPE_UP, PIPE_DOWN),
    (0, 1, PIPE_DOWN, PIPE_UP),
    (-1, 0, PIPE_LEFT, PIPE_RIGHT),
    (1, 0, PIPE_RIGHT, PIPE_LEFT),
];
/// The cell outside each side of `b`, the way out and the side.
fn doors(b: &MapBox) -> Vec<(At, usize, Side)> {
    let (x, y) = (b.x + b.width / 2, b.middle_row());
    let mut out = vec![((b.x + b.width, y), 3, Side::Right)];
    for x in [x, b.x + b.width / 6, b.x + b.width * 5 / 6] {
        if b.y > 0 { out.push(((x, b.y - 1), 0, Side::Above)); }
        out.push(((x, b.y + b.height), 1, Side::Below));
    }
    if b.x > 0 { out.push(((b.x - 1, y), 2, Side::Left)); }
    out
}
pub fn route(map: &MapLayout, from: &MapBox, to: &MapBox, used: &BTreeMap<At, u8>, own: &BTreeSet<At>) -> Option<(Vec<(At, u8)>, Side, Side)> {
    let blocked = |at: At| at.0 >= map.width || at.1 >= map.height || map.boxes.iter().any(|b| covers(b, (at.0, at.0), (at.1, at.1)));
    let mut heap = BinaryHeap::new();
    let mut best: BTreeMap<(At, usize), usize> = BTreeMap::new();
    let mut came: BTreeMap<(At, usize), (At, usize)> = BTreeMap::new();
    for (at, dir, _) in doors(from) { if !blocked(at) { best.insert((at, dir), 0); heap.push(Reverse((0_usize, at, dir))); } }
    let goals = doors(to);
    while let Some(Reverse((cost, at, dir))) = heap.pop() {
        if best.get(&(at, dir)).is_some_and(|b| *b < cost) { continue; }
        // Into the side: the way in is against the way out of it.
        let arms = used.get(&at).copied().filter(|_| !own.contains(&at));
        let along = |d: usize| arms.is_none_or(|a| a & (DIRS[d].2 | DIRS[d].3) == 0);
        if let Some((_, out, side)) = goals.iter().find(|(g, out, _)| *g == at && DIRS[*out].3 == DIRS[dir].2) && along(dir) {
            let _ = out;
            let mut path = vec![(at, DIRS[dir].2 | DIRS[dir].3)];
            let mut state = (at, dir);
            while let Some(&before) = came.get(&state) {
                path.push((before.0, DIRS[state.1].2 | DIRS[before.1].3));
                state = before;
            }
            let start = doors(from).into_iter().find(|(d, w, _)| (*d, *w) == state)?.2;
            return Some((path, start, *side));
        }
        for (turn, (dx, dy, ..)) in DIRS.iter().enumerate() {
            if DIRS[turn].2 == DIRS[dir].3 { continue; }
            // Over another line only straight across it.
            if arms.is_some() && (turn != dir || !along(dir)) { continue; }
            let (Some(x), Some(y)) = (at.0.checked_add_signed(*dx), at.1.checked_add_signed(*dy)) else { continue };
            let next = (x, y);
            if blocked(next) { continue; }
            let near = own.contains(&next);
            let step = if near { 1 } else if *dy == 0 { 2 } else { 4 };
            let cross = if used.contains_key(&next) && !near { 12 } else { 0 };
            let cost = cost + step + cross + if turn == dir { 0 } else { 10 };
            if best.get(&(next, turn)).is_none_or(|b| cost < *b) {
                best.insert((next, turn), cost); came.insert((next, turn), (at, dir));
                heap.push(Reverse((cost, next, turn)));
            }
        }
    }
    None
}
pub fn plan(map: &MapLayout, links: &[&MapLink], used: &BTreeMap<At, u8>) -> Option<Vec<(Vec<(At, u8)>, Side, Side)>> {
    let mut own = BTreeSet::new();
    links.iter().map(|link| {
        let (from, to) = ends(map, link)?;
        let found = route(map, from, to, used, &own)?;
        own.extend(found.0.iter().map(|c| c.0));
        Some(found)
    }).collect()
}
pub(super) fn goal(pipes: &mut Pipes<'_>, map: &MapLayout, links: &[&MapLink], theme: &UiTheme, alone: bool) -> bool {
    // A cell with every arm can't be crossed.
    let arms = |p: &Pipe| if alone && p.rank == Rank::BetweenCards { 15 } else { p.arms };
    let used: BTreeMap<At, u8> = pipes.cells.iter().map(|(at, p)| (*at, arms(p))).collect();
    let Some(paths) = plan(map, links, &used).or_else(|| if alone { None } else { plan(map, links, &BTreeMap::new()) }) else { return false };
    for (link, (path, start, end)) in links.iter().zip(paths) {
        let (from, to) = ends(map, link).unwrap_or((&map.boxes[0], &map.boxes[0]));
        let color = link_color(link.style, theme);
        let door = (path[0].0.0, path[path.len() - 1].0.0);
        for (at, arms) in path { pipes.add(at, Pipe { rank: Rank::BetweenCards, arms, color }); }
        for (i, (b, side)) in [(from, start), (to, end)].into_iter().enumerate() {
            let at = match side { Side::Above | Side::Below => if i == 0 { door.1 } else { door.0 }, _ => b.middle_row() };
            pipes.joints.add(b, at, side, Rank::BetweenCards, color);
        }
    }
    true
}
