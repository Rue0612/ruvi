//! A [`FlowLayout::Grid`] map, the parts of a program from above: each card in the cell its place says, all of
//! one size. The selected card shows its links, and the view goes where most
//! of the cards they lead to are.

use super::super::card::{FlowLayout, FlowPlace};
use super::super::session::FlowSession;
use super::modules::{part_box, parts, trail};
use super::placed::cards_of;
use super::{MapLayout, MapLink, MapPlacement, MapView};
use crate::flow::FlowStyle;

/// Columns and rows of a card.
const CARD: (usize, usize) = (22, 3);
/// Columns and rows from one card to the next. The three columns between two
/// have the lines out of the left one, those into the right one, and their
/// arrow head. The two rows between have the lines from the upper cards and
/// those to the lower ones.
const CELL: (usize, usize) = (25, 5);
/// The first card's column and row.
const FIRST: (usize, usize) = (2, 1);
/// The fewest linked cards that have to come into the view for it to move
/// while the selected card is in it, and one in how many of those it would
/// then show. Fewer are not worth moving everything.
const WORTH_MOVING: usize = 2;
const WORTH_SHARE: usize = 3;

/// Lays out the outer map of `session`.
pub(super) fn layout(session: &FlowSession, view: &MapView) -> MapLayout {
    let is_part: Vec<_> = parts(session).collect();
    let mut cards = cards_of(session, None);
    cards.retain(|(node, _)| is_part.contains(node));
    let id_of = |at: usize| session.nodes[cards[at].0].id.as_str();
    let position = |id: &str| (0..cards.len()).find(|at| id_of(*at) == id);
    let wanted = [view.selected.as_deref(), Some(session.active_node.as_str())];
    let selected = wanted.into_iter().flatten().find_map(position).unwrap_or(0);
    // A card over the first one or to its left moves all of them.
    let first = |side: fn(&FlowPlace) -> i16| {
        let sides = cards.iter().map(|(_, at)| side(at));
        sides.fold(0, i16::min)
    };
    let (left, top) = (first(|at| at.column), first(|at| at.row));
    let cell = |at: FlowPlace| {
        let from = |start: i16, n: i16| usize::from(n.abs_diff(start));
        (from(left, at.column), from(top, at.row))
    };
    let mut boxes: Vec<_> = cards
        .iter()
        .map(|(node, at)| {
            let (column, row) = cell(*at);
            let at = (FIRST.0 + column * CELL.0, FIRST.1 + row * CELL.1);
            part_box(session, *node, at, CARD.0)
        })
        .collect();
    let link = |edge: &crate::flow::FlowEdgeState| {
        let (from, to) = (position(&edge.from)?, position(&edge.to)?);
        let of_it = from != to && (from == selected || to == selected);
        of_it.then_some(MapLink {
            from,
            to,
            tree: false,
            label: None,
            style: edge.style,
            dimmed: false,
        })
    };
    let links: Vec<_> = session.edges.iter().filter_map(link).collect();
    for (at, b) in boxes.iter_mut().enumerate() {
        b.selected = at == selected;
        let is_linked = links.iter().any(|l| l.from == at || l.to == at);
        b.dimmed = !b.selected && !is_linked;
        if let Some(card) = b.card.as_mut().filter(|_| b.selected) {
            card.style = FlowStyle::Info;
        }
    }
    let trail = cards.get(selected).map(|(node, _)| trail(session, *node));
    let size = cards.iter().map(|(_, at)| cell(*at));
    let size = size.fold((0, 0), |a, b| (a.0.max(b.0 + 1), a.1.max(b.1 + 1)));
    MapLayout {
        width: size.0 * CELL.0,
        height: size.1 * CELL.1,
        boxes,
        links,
        trail: trail.unwrap_or_default(),
        shape: FlowLayout::Grid,
        ..MapLayout::default()
    }
}

/// Where the view of `map` goes: where the selected card and most of those
/// linked to it are whole, as near as can be to where it is `now`. It stays
/// there while the card shows and moving would bring too few.
pub(super) fn framed(
    map: &MapLayout,
    view: (usize, usize),
    now: Option<MapPlacement>,
) -> MapPlacement {
    let pad = |size: usize, view: usize| view.saturating_sub(size) / 2;
    let pads = (pad(map.width, view.0), pad(map.height, view.1));
    let starts = |size: usize, view: usize, cell: usize| {
        let last = size.saturating_sub(view);
        (0..=last.div_ceil(cell)).map(move |at| (at * cell).min(last))
    };
    let is_whole = |at: usize, (x, y): (usize, usize)| {
        let b = &map.boxes[at];
        let fits = |start: usize, size: usize, from: usize, view: usize| {
            start >= from && start + size <= from + view
        };
        fits(b.x, b.width, x, view.0) && fits(b.y, b.height, y, view.1)
    };
    let selected = map.boxes.iter().position(|b| b.selected).unwrap_or(0);
    let linked: Vec<_> = (0..map.boxes.len())
        .filter(|at| *at != selected && !map.boxes[*at].dimmed)
        .collect();
    let shown = |at: (usize, usize)| linked.iter().filter(|card| is_whole(**card, at)).count();
    let here = now.map_or((0, 0), |now| (now.scroll_x, now.scroll_y));
    let far = |(x, y): (usize, usize)| x.abs_diff(here.0) / CELL.0 + y.abs_diff(here.1) / CELL.1;
    let all = starts(map.height, view.1, CELL.1)
        .flat_map(|y| starts(map.width, view.0, CELL.0).map(move |x| (x, y)));
    let best = all
        .filter(|at| !map.boxes.is_empty() && is_whole(selected, *at))
        .map(|at| (shown(at), std::cmp::Reverse(far(at)), at))
        .max();
    let to = match best {
        Some((most, _, at)) => {
            let more = most.saturating_sub(shown(here));
            let is_worth = more >= WORTH_MOVING && more * WORTH_SHARE >= most;
            let stays = now.is_some() && is_whole(selected, here) && !is_worth;
            if stays { here } else { at }
        }
        // The window is smaller than a card.
        None => map.selected().map_or(here, |b| (b.x, b.y)),
    };
    MapPlacement {
        pad_cols: pads.0,
        pad_rows: pads.1,
        scroll_x: to.0,
        scroll_y: to.1,
    }
}

#[cfg(test)]
#[path = "grid_tests.rs"]
mod tests;
