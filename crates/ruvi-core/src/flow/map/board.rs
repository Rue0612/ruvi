//! The [`FlowLayout::Columns`] map, a board, and the [`FlowLayout::Stages`]
//! one, a timeline. The cards of each column stand one under the other, and
//! the columns share the view's width. A timeline also has an arrow from each
//! card to those that wait for it to end. Inside a team, or whatever map the
//! user went into, only the cards of that map show.

use std::collections::BTreeMap;

use super::super::card::{FlowBorder, FlowColumnState, FlowLayout};
use super::super::session::FlowSession;
use super::around::{CARD_COLUMN_GAP, MIN_CARD_WIDTH, card_box};
use super::nav::MapDirection;
use super::{MapBox, MapLayout, MapLink, MapSizes, MapView, placed};
use crate::flow::{FlowNodeState, FlowStyle};

/// Rows of the headings: an empty one, their text and the line under it. They
/// stay on screen while the cards scroll under them.
pub const BOARD_HEAD_ROWS: usize = 3;
/// Empty rows between the headings and the first cards.
const HEAD_GAP: usize = 1;
/// Empty columns between two columns of cards.
const COLUMN_GAP: usize = 1;
/// Empty rows between two cards.
const ROW_GAP: usize = 1;
/// Empty columns at both ends of the board, under the ends of the first row.
const EDGE: usize = 1;
/// The widest a column gets.
const MAX_COLUMN_WIDTH: usize = 40;

/// One column of a board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapColumn {
    /// Its heading.
    pub label: String,
    /// Style of the heading.
    pub style: FlowStyle,
    /// How many cards it has.
    pub cards: usize,
    /// Left column, in map cells.
    pub x: usize,
    /// Width in cells.
    pub width: usize,
}

/// The heading `node` stands under when the flow is seen as `layout`.
fn heading(layout: FlowLayout, node: &FlowNodeState) -> Option<&str> {
    match layout {
        FlowLayout::Columns => node.group.as_deref(),
        FlowLayout::Stages => node.card.as_ref()?.stage.as_deref(),
        FlowLayout::Tree | FlowLayout::Around => None,
    }
}

/// The nodes on the board of map `level`, or on the whole board.
fn nodes_on(session: &FlowSession, level: Option<&str>) -> Vec<usize> {
    let on = |node: &FlowNodeState| {
        let map = node.card.as_ref().and_then(|c| c.map.as_deref());
        heading(session.layout, node).is_some() && (level.is_none() || map == level)
    };
    let nodes = session.nodes.iter().enumerate();
    nodes.filter(|(_, n)| on(n)).map(|(at, _)| at).collect()
}

/// The columns of the board and the nodes in each. A heading the flow doesn't
/// list comes after those it does, so no card gets lost.
fn columns(session: &FlowSession, level: Option<&str>) -> Vec<(FlowColumnState, Vec<usize>)> {
    let listed = match session.layout {
        FlowLayout::Stages => &session.stages,
        _ => &session.columns,
    };
    let mut columns: Vec<_> = listed.iter().map(|c| (c.clone(), Vec::new())).collect();
    for index in nodes_on(session, level) {
        let Some(label) = heading(session.layout, &session.nodes[index]) else {
            continue;
        };
        if let Some((_, nodes)) = columns.iter_mut().find(|(c, _)| c.label == label) {
            nodes.push(index);
        } else {
            let column = FlowColumnState {
                label: label.to_owned(),
                style: FlowStyle::Default,
            };
            columns.push((column, vec![index]));
        }
    }
    columns
}

/// The nodes of the board of map `level`, column by column.
pub(super) fn in_order(session: &FlowSession, level: Option<&str>) -> Vec<usize> {
    let columns = columns(session, level).into_iter();
    columns.flat_map(|(_, nodes)| nodes).collect()
}

/// Whether node `id` has a column.
fn is_on(session: &FlowSession, id: &str) -> bool {
    let mut nodes = session.nodes.iter();
    nodes.any(|n| n.id == id && heading(session.layout, n).is_some())
}

/// Whether node `id` has a column on the board or the timeline.
pub(super) fn is_task(session: &FlowSession, id: &str) -> bool {
    let layouts = [FlowLayout::Columns, FlowLayout::Stages];
    let mut nodes = session.nodes.iter();
    let node = nodes.find(|n| n.id == id);
    node.is_some_and(|n| layouts.iter().any(|layout| heading(*layout, n).is_some()))
}

/// The width of each of `count` columns `gap` apart: as many as fit are in
/// the view.
fn column_width(count: usize, view: usize, gap: usize) -> usize {
    let room = view.saturating_sub(2 * EDGE) + gap;
    let shown = (room / (MIN_CARD_WIDTH + gap)).clamp(1, count.max(1));
    (room / shown - gap).clamp(MIN_CARD_WIDTH, MAX_COLUMN_WIDTH)
}

/// The arrows of a timeline, each from a card to one that waits for it.
fn arrows(session: &FlowSession, boxes: &[MapBox]) -> Vec<MapLink> {
    let at: BTreeMap<&str, usize> = boxes
        .iter()
        .enumerate()
        .map(|(at, b)| (b.id.as_str(), at))
        .collect();
    let mut arrows = Vec::new();
    for node in &session.nodes {
        let Some(&to) = at.get(node.id.as_str()) else {
            continue;
        };
        let after = node.card.iter().flat_map(|card| &card.after);
        let before = after.filter_map(|id| at.get(id.as_str()));
        arrows.extend(before.filter(|from| **from != to).map(|&from| MapLink {
            from,
            to,
            tree: false,
            label: None,
            style: FlowStyle::Accent,
            dimmed: false,
        }));
    }
    arrows
}

/// Whether the card has its label and status on a row of their own, over its
/// title: a column is too narrow for all three on one.
#[must_use]
pub fn has_top_row(b: &MapBox) -> bool {
    let Some(card) = &b.card else {
        return false;
    };
    card.border == FlowBorder::None && (!card.label.is_empty() || card.status.is_some())
}

/// Lays out the board or timeline of `session`.
pub(super) fn layout(session: &FlowSession, view: &MapView, sizes: MapSizes) -> MapLayout {
    let level = view.level.as_deref();
    let level = level.filter(|name| placed::exists(session, Some(name)));
    let columns = columns(session, level);
    let timeline = session.layout == FlowLayout::Stages;
    let gap = if timeline {
        CARD_COLUMN_GAP
    } else {
        COLUMN_GAP
    };
    let width = column_width(columns.len(), sizes.view.0, gap);
    let mut map = MapLayout {
        // Never narrower or shorter than the view, which keeps the board at
        // its top left.
        width: sizes.view.0,
        height: sizes.view.1,
        shape: session.layout,
        ..MapLayout::default()
    };
    for (at, (column, nodes)) in columns.into_iter().enumerate() {
        let x = EDGE + at * (width + gap);
        let mut y = BOARD_HEAD_ROWS + HEAD_GAP;
        for node in &nodes {
            let mut card = card_box(session, *node, (x, y), width);
            card.height += usize::from(has_top_row(&card));
            y += card.height + ROW_GAP;
            map.height = map.height.max(y - ROW_GAP);
            map.boxes.push(card);
        }
        map.width = map.width.max(x + width + EDGE);
        map.columns.push(MapColumn {
            label: column.label,
            style: column.style,
            cards: nodes.len(),
            x,
            width,
        });
    }
    let wanted = [view.selected.as_deref(), Some(session.active_node.as_str())];
    let mut wanted = wanted.into_iter().flatten();
    let at = wanted.find_map(|id| map.boxes.iter().position(|b| b.id == id));
    if let Some(b) = map.boxes.get_mut(at.unwrap_or(0)) {
        b.selected = true;
    }
    if timeline {
        map.links = arrows(session, &map.boxes);
    }
    if level.is_some() {
        map.trail = placed::trail_to(session, view);
        map.level = map.trail.last().cloned();
    }
    map
}

/// The card to select from the selected one toward `direction`: the next in
/// its column, or the one nearest to its row in the next column with cards.
pub(super) fn toward(map: &MapLayout, direction: MapDirection) -> Option<String> {
    let from = map.selected()?;
    let row = |b: &&MapBox| b.middle_row().abs_diff(from.middle_row());
    let column = |b: &&MapBox| b.x.abs_diff(from.x);
    let there = map.boxes.iter().filter(|b| match direction {
        MapDirection::Left => b.x < from.x,
        MapDirection::Right => b.x > from.x,
        MapDirection::Up => b.x == from.x && b.y < from.y,
        MapDirection::Down => b.x == from.x && b.y > from.y,
    });
    let nearest = there.min_by_key(|b| (column(b), row(b)));
    nearest.map(|b| b.id.clone())
}

/// The next card of the board, column by column, or the previous one.
pub(super) fn step(map: &MapLayout, forward: bool) -> Option<String> {
    let at = map.boxes.iter().position(|b| b.selected)?;
    let next = if forward {
        at.checked_add(1)
    } else {
        at.checked_sub(1)
    };
    next.and_then(|at| map.boxes.get(at)).map(|b| b.id.clone())
}

impl MapView {
    /// Selects the first card of the board.
    pub(super) fn whole_board(&mut self, session: &mut FlowSession, sizes: MapSizes) {
        let map = self.layout_cached(session, sizes);
        if let Some(first) = map.boxes.first() {
            let _ = self.select(session, &first.id);
        }
        self.reframe();
    }
}

/// Whether [`MapView::follow`] can go to node `id` of `session`.
pub(super) fn can_follow(session: &FlowSession, id: &str) -> bool {
    !session.layout.is_board() || is_on(session, id)
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
