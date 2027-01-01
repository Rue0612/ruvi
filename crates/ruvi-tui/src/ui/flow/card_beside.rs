//! The lines of every card beside the middle one, drawn group by group. The
//! search for them is kept between frames: it runs again only when the map
//! changes, so that moving the cursor stays fast.

#[cfg(test)]
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::flow::map::{MapBox, MapLayout, MapLink};

use crate::ui::grid::Color;
#[cfg(test)]
use crate::ui::render::UiTheme;

use super::card_joints::Joints;
#[cfg(test)]
use super::card_links::link_color;
use super::card_links::{Pipe, Pipes, ends};
#[cfg(test)]
use super::card_route::ALL_LOOKS;

/// How many more times the groups are drawn, another one first each time,
/// when a link is left out or goes a long way round.
const MORE_TRIES: usize = 3;
/// How much longer than straight the lines of a card may be before another
/// order is worth a try.
const SHORT_ENOUGH: usize = 40;

pub(super) type Link<'a> = (&'a MapBox, &'a MapBox, Color);
pub(super) type Cells = BTreeMap<(usize, usize), Pipe>;

/// All that the lines depend on: the size, the cards, what is already drawn
/// and the groups.
#[cfg(test)]
#[derive(PartialEq, Eq)]
struct Key {
    size: (usize, usize),
    detour: usize,
    cards: Vec<[usize; 4]>,
    drawn: Vec<((usize, usize), Pipe)>,
    groups: Vec<Vec<(usize, usize, Color)>>,
}

/// The lines that kept apart, the cells of those of each group, and the
/// links left out, by group and place in it.
#[derive(Clone)]
pub(super) struct Found {
    pub(super) cells: Cells,
    pub(super) joints: Joints,
    pub(super) own: Vec<BTreeSet<(usize, usize)>>,
    pub(super) left_out: Vec<(usize, usize)>,
}

#[cfg(test)]
thread_local! {
    static LAST: RefCell<Option<(Key, Found)>> = const { RefCell::new(None) };
}

/// One way to draw the groups: the order, the lines and how good they are.
struct Try {
    order: Vec<usize>,
    found: Found,
    /// How much longer than straight the lines of each group are together.
    longer: Vec<usize>,
}

impl Try {
    /// Fewer links left out first, then shorter lines.
    fn score(&self) -> (usize, usize) {
        (self.found.left_out.len(), self.longer.iter().sum())
    }

    /// The group most in need of going first that has not yet: one with a
    /// link left out, else the one furthest from straight.
    fn worst(&self, tried: &[bool]) -> Option<usize> {
        let need = |at: usize| {
            let missing = self.found.left_out.iter().any(|&(g, _)| g == at);
            (missing, self.longer[at])
        };
        let waiting = self.order.iter().skip(1).copied();
        let waiting = waiting.filter(|&at| !tried[at] && need(at) > (false, SHORT_ENOUGH));
        waiting.max_by_key(|&at| need(at))
    }
}

impl Pipes<'_> {
    fn try_order(&mut self, groups: &[Vec<Link<'_>>], order: Vec<usize>) -> Try {
        let mut pipes = self.copy();
        let mut longer = vec![0; groups.len()];
        let mut own = vec![BTreeSet::new(); groups.len()];
        let mut left_out = Vec::new();
        for &group in &order {
            for (at, &link) in groups[group].iter().enumerate() {
                match pipes.route(link, (&mut own[group], true)) {
                    Some(extra) => longer[group] += extra,
                    None => left_out.push((group, at)),
                }
            }
        }
        self.looks = pipes.looks;
        let found = Found {
            cells: pipes.cells,
            joints: pipes.joints,
            own,
            left_out,
        };
        Try {
            order,
            found,
            longer,
        }
    }

    /// Draws every link that can keep apart. A line drawn early can be in the
    /// way of others, so the cards with links left out or far round go first
    /// in the next tries, and the best try stays.
    pub(super) fn all_apart(&mut self, groups: &[Vec<Link<'_>>]) -> Found {
        let mut best = self.try_order(groups, (0..groups.len()).collect());
        let mut tried = vec![false; groups.len()];
        for _ in 0..MORE_TRIES {
            if self.looks == 0 {
                break;
            }
            let Some(first) = best.worst(&tried) else {
                break;
            };
            tried[first] = true;
            let mut order = best.order.clone();
            order.sort_by_key(|&at| at != first);
            let next = self.try_order(groups, order);
            if next.score() < best.score() {
                best = next;
            }
        }
        best.found
    }
}

/// Orders beside-link groups shortest first so a long line drawn first does
/// not get in the way of several shorter ones.
pub(super) fn sort_beside(map: &MapLayout, beside: &mut [Vec<&MapLink>]) {
    let length = |link: &&MapLink| {
        ends(map, link).map_or(0, |(a, b)| {
            (a.x + a.width / 2).abs_diff(b.x + b.width / 2)
                + a.middle_row().abs_diff(b.middle_row())
        })
    };
    beside.sort_by_key(|links| links.iter().map(length).sum::<usize>());
}

/// Draws the groups of `beside`, the links of one card each, over the lines
/// `pipes` has.
#[cfg(test)]
pub(super) fn draw_beside(
    pipes: &mut Pipes<'_>,
    map: &MapLayout,
    mut beside: Vec<Vec<&MapLink>>,
    theme: &UiTheme,
) {
    if beside.is_empty() {
        return;
    }
    sort_beside(map, &mut beside);
    let groups: Vec<Vec<Link<'_>>> = beside
        .iter()
        .map(|links| {
            let drawn = links.iter().filter_map(|link| {
                let (from, to) = ends(map, link)?;
                Some((from, to, link_color(link.style, theme)))
            });
            drawn.collect()
        })
        .collect();
    let key = Key {
        size: pipes.size,
        detour: pipes.detour,
        cards: map
            .boxes
            .iter()
            .map(|b| [b.x, b.y, b.width, b.height])
            .collect(),
        drawn: pipes.cells.iter().map(|(at, p)| (*at, *p)).collect(),
        groups: beside
            .iter()
            .zip(&groups)
            .map(|(links, group)| {
                let colors = group.iter().map(|g| g.2);
                links
                    .iter()
                    .zip(colors)
                    .map(|(l, c)| (l.from, l.to, c))
                    .collect()
            })
            .collect(),
    };
    let kept = LAST.with_borrow(|last| {
        let same = last.as_ref().filter(|(k, _)| *k == key);
        same.map(|(_, found)| found.clone())
    });
    let found = kept.unwrap_or_else(|| {
        let found = pipes.all_apart(&groups);
        LAST.set(Some((key, found.clone())));
        found
    });
    pipes.cells = found.cells;
    pipes.joints = found.joints;
    // Those of the card under the cursor, or of one it is linked to, show
    // whatever they cross.
    let selected = map.boxes.iter().position(|b| b.selected);
    let mut own = found.own;
    // Counted apart: these are the same whether `found` was kept or not.
    pipes.looks = ALL_LOOKS;
    for (group, at) in found.left_out {
        let link = beside[group][at];
        if selected == Some(link.from) || selected == Some(link.to) {
            pipes.route(groups[group][at], (&mut own[group], false));
        }
    }
}

#[cfg(test)]
#[path = "card_beside_tests.rs"]
mod tests;
