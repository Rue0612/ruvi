//! The lines of every card beside the middle one, drawn group by group. The
//! search for them is kept between frames: it runs again only when the map
//! changes, so that moving the cursor stays fast.

use std::cell::RefCell;
use std::collections::BTreeMap;

use ruvi_core::flow::map::{MapBox, MapLayout, MapLink};

use crate::ui::grid::Color;
use crate::ui::render::UiTheme;

use super::card_joints::Joints;
use super::card_links::{Pipe, Pipes, ends, link_color};

/// How many more times the groups are drawn, those left out first, when some
/// are left out.
const MORE_TRIES: usize = 3;

type Link<'a> = (&'a MapBox, &'a MapBox, Color);
type Cells = BTreeMap<(usize, usize), Pipe>;

/// All that the lines depend on: the size, the cards, what is already drawn
/// and the groups.
#[derive(PartialEq, Eq)]
struct Key {
    size: (usize, usize),
    cards: Vec<[usize; 4]>,
    drawn: Vec<((usize, usize), u8)>,
    groups: Vec<Vec<(usize, usize, Color)>>,
}

/// The lines with the groups that kept apart, and the groups left out.
#[derive(Clone)]
struct Found {
    cells: Cells,
    joints: Joints,
    left_out: Vec<usize>,
}

thread_local! {
    static LAST: RefCell<Option<(Key, Found)>> = const { RefCell::new(None) };
}

impl Pipes<'_> {
    /// Draws every group that can keep apart. A group drawn early can be in
    /// the way of several, so those left out go first in the next try, and
    /// the try that left out the fewest stays.
    fn all_apart(&self, groups: &[Vec<Link<'_>>]) -> Found {
        let mut order: Vec<usize> = (0..groups.len()).collect();
        let mut best: Option<Found> = None;
        for _ in 0..=MORE_TRIES {
            let mut pipes = self.copy();
            let left_out: Vec<usize> = order
                .iter()
                .copied()
                .filter(|&at| !pipes.group(&groups[at], true))
                .collect();
            order.sort_by_key(|at| !left_out.contains(at));
            if best
                .as_ref()
                .is_none_or(|b| left_out.len() < b.left_out.len())
            {
                best = Some(Found {
                    cells: pipes.cells,
                    joints: pipes.joints,
                    left_out,
                });
            }
            if best.as_ref().is_some_and(|b| b.left_out.is_empty()) {
                break;
            }
        }
        best.unwrap_or_else(|| Found {
            cells: self.cells.clone(),
            joints: self.joints.clone(),
            left_out: Vec::new(),
        })
    }
}

/// Draws the groups of `beside`, the links of one card each, over the lines
/// `pipes` has.
pub(super) fn draw_beside(
    pipes: &mut Pipes<'_>,
    map: &MapLayout,
    mut beside: Vec<Vec<&MapLink>>,
    theme: &UiTheme,
) {
    if beside.is_empty() {
        return;
    }
    // Short ones first: a long line drawn first can be in the way of several.
    let length = |link: &&MapLink| {
        ends(map, link).map_or(0, |(a, b)| {
            (a.x + a.width / 2).abs_diff(b.x + b.width / 2)
                + a.middle_row().abs_diff(b.middle_row())
        })
    };
    beside.sort_by_key(|links| links.iter().map(length).sum::<usize>());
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
        cards: map
            .boxes
            .iter()
            .map(|b| [b.x, b.y, b.width, b.height])
            .collect(),
        drawn: pipes.cells.iter().map(|(at, p)| (*at, p.arms)).collect(),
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
    for at in found.left_out {
        let touched = |l: &&MapLink| selected == Some(l.from) || selected == Some(l.to);
        if beside[at].iter().any(touched) {
            pipes.group(&groups[at], false);
        }
    }
}
