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
use super::{MapBox, MapFolders, MapLayout, MapLink, MapSizes, MapView, folders, placed};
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
pub(super) fn heading(layout: FlowLayout, node: &FlowNodeState) -> Option<&str> {
    match layout {
        FlowLayout::Columns => node.group.as_deref(),
        FlowLayout::Stages => node.card.as_ref()?.stage.as_deref(),
        FlowLayout::Tree | FlowLayout::Around | FlowLayout::Modules | FlowLayout::Grid => None,
    }
}

/// The nodes on the board of map `level`, or on the whole board.
fn nodes_on(session: &FlowSession, level: Option<&str>) -> Vec<usize> {
    let has_heading = |at: &usize| heading(session.layout, &session.nodes[*at]).is_some();
    let nodes = (0..session.nodes.len()).filter(has_heading);
    nodes.filter(|at| is_in(session, *at, level)).collect()
}

/// Whether node `at` is on map `level`, or that is the whole board.
fn is_in(session: &FlowSession, at: usize, level: Option<&str>) -> bool {
    let card = session.nodes[at].card.as_ref();
    level.is_none() || card.and_then(|c| c.map.as_deref()) == level
}

/// The columns of the board and the nodes in each. A heading the flow doesn't
/// list comes after those it does, so no card gets lost.
fn columns(session: &FlowSession, shown: Vec<usize>) -> Vec<(FlowColumnState, Vec<usize>)> {
    let listed = match session.layout {
        FlowLayout::Stages => &session.stages,
        _ => &session.columns,
    };
    let mut columns: Vec<_> = listed.iter().map(|c| (c.clone(), Vec::new())).collect();
    for index in shown {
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
    if let Some(mut nodes) = folders::in_order(session) {
        nodes.retain(|node| is_in(session, *node, level));
        return nodes;
    }
    let columns = columns(session, nodes_on(session, level)).into_iter();
    columns.flat_map(|(_, nodes)| nodes).collect()
}

/// Whether the board shows node `id`.
fn is_on(session: &FlowSession, id: &str) -> bool {
    session.node_index(id).is_some_and(|at| {
        folders::can_show(session, at)
            .unwrap_or_else(|| heading(session.layout, &session.nodes[at]).is_some())
    })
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

/// One column of the board: its heading, and its cards in one or more columns
/// side by side.
struct Column {
    head: FlowColumnState,
    steps: Vec<Vec<usize>>,
}

/// The columns that are on screen, and what they are the cards of.
struct Shown {
    columns: Vec<Column>,
    folders: MapFolders,
    /// Whether the cards show as a list.
    list: bool,
}

/// What the board of map `level` shows. Under folders, only the cards of the
/// open one do, each to the right of those it waits for.
fn shown(session: &FlowSession, view: &MapView, level: Option<&str>, sizes: MapSizes) -> Shown {
    let Some(mut open) = folders::open(session, view, sizes) else {
        let columns = columns(session, nodes_on(session, level)).into_iter();
        let columns = columns.map(|(head, nodes)| Column {
            head,
            steps: vec![nodes],
        });
        return Shown {
            columns: columns.collect(),
            folders: MapFolders::default(),
            list: false,
        };
    };
    open.nodes.retain(|node| is_in(session, *node, level));
    let columns = if open.list {
        let folder = open.row.open();
        let card = folder.and_then(|folder| folder.card.as_ref());
        vec![Column {
            head: FlowColumnState {
                label: card.map_or_else(String::new, |card| card.label.clone()),
                style: FlowStyle::Default,
            },
            steps: vec![open.nodes],
        }]
    } else {
        let columns = columns(session, open.nodes).into_iter();
        let columns = columns.map(|(head, nodes)| Column {
            head,
            steps: folders::steps(session, &nodes),
        });
        columns.collect()
    };
    Shown {
        columns,
        folders: open.row,
        list: open.list,
    }
}

/// The card of `node` on a board, or its row in a `list`.
fn card_on(
    session: &FlowSession,
    node: usize,
    at: (usize, usize),
    (width, list): (usize, bool),
) -> MapBox {
    let mut b = card_box(session, node, at, width);
    if list {
        b.height = 1;
        if let Some(card) = &mut b.card {
            card.border = FlowBorder::None;
            card.lines.clear();
        }
    } else {
        b.height += usize::from(has_top_row(&b));
    }
    b
}

/// Lays out the board or timeline of `session`.
pub(super) fn layout(session: &FlowSession, view: &MapView, sizes: MapSizes) -> MapLayout {
    let level = view.level.as_deref();
    let level = level.filter(|name| placed::exists(session, Some(name)));
    let Shown {
        columns,
        folders,
        list,
    } = shown(session, view, level, sizes);
    let timeline = session.layout == FlowLayout::Stages;
    let gap = if timeline {
        CARD_COLUMN_GAP
    } else {
        COLUMN_GAP
    };
    let count = columns.iter().map(|c| c.steps.len().max(1)).sum();
    let width = if list {
        sizes.view.0.saturating_sub(2 * EDGE).max(MIN_CARD_WIDTH)
    } else {
        column_width(count, sizes.view.0, gap)
    };
    let row_gap = if list { 0 } else { ROW_GAP };
    let mut map = MapLayout {
        // Never narrower or shorter than the view, which keeps the board at
        // its top left.
        width: sizes.view.0,
        height: sizes.view.1,
        shape: session.layout,
        folders,
        list,
        ..MapLayout::default()
    };
    let mut x = EDGE;
    for column in columns {
        let start = x;
        // A heading without cards has its place too.
        for step in 0..column.steps.len().max(1) {
            x = start + step * (width + gap);
            let mut y = map.head_rows() + HEAD_GAP;
            for node in column.steps.get(step).into_iter().flatten() {
                let card = card_on(session, *node, (x, y), (width, list));
                y += card.height + row_gap;
                map.height = map.height.max(y - row_gap);
                map.boxes.push(card);
            }
        }
        map.width = map.width.max(x + width + EDGE);
        map.columns.push(MapColumn {
            label: column.head.label,
            style: column.head.style,
            cards: column.steps.iter().map(Vec::len).sum(),
            x: start,
            width: x + width - start,
        });
        x += width + gap;
    }
    mark_selected(&mut map, session, view);
    if timeline {
        map.links = arrows(session, &map.boxes);
    }
    if level.is_some() {
        map.trail = placed::trail_to(session, view);
        map.level = map.trail.last().cloned();
    }
    map
}

/// Selects the card the user is on. One that is not there leaves the selection
/// to the open folder, or to the first card.
fn mark_selected(map: &mut MapLayout, session: &FlowSession, view: &MapView) {
    let wanted = [view.selected.as_deref(), Some(session.active_node.as_str())];
    let mut wanted = wanted.into_iter().flatten();
    let at = if map.folders.boxes.is_empty() {
        wanted.find_map(|id| map.boxes.iter().position(|b| b.id == id))
    } else {
        // Only the first one says which folder is open.
        let id = wanted.find(|id| session.node_index(id).is_some());
        id.and_then(|id| map.boxes.iter().position(|b| b.id == id))
    };
    let open = map.folders.open;
    let selected = match (at, map.folders.boxes.get_mut(open)) {
        (None, Some(folder)) => Some(folder),
        (at, _) => map.boxes.get_mut(at.unwrap_or(0)),
    };
    if let Some(b) = selected {
        b.selected = true;
    }
}

/// The card to select from the selected one toward `direction`: the next in
/// its column, or the one nearest to its row in the next column with cards.
pub(super) fn toward(
    session: &FlowSession,
    map: &MapLayout,
    direction: MapDirection,
) -> Option<String> {
    let Some(from) = map.selected_card() else {
        return folders::toward(session, map, direction);
    };
    let row = |b: &&MapBox| b.middle_row().abs_diff(from.middle_row());
    let column = |b: &&MapBox| b.x.abs_diff(from.x);
    let there = map.boxes.iter().filter(|b| match direction {
        MapDirection::Left => b.x < from.x,
        MapDirection::Right => b.x > from.x,
        MapDirection::Up => b.x == from.x && b.y < from.y,
        MapDirection::Down => b.x == from.x && b.y > from.y,
    });
    let nearest = there.min_by_key(|b| (column(b), row(b)));
    let nearest = nearest.map(|b| b.id.clone());
    nearest.or_else(|| folders::toward(session, map, direction))
}

/// The next card of the board, column by column, or the previous one.
pub(super) fn step(map: &MapLayout, forward: bool) -> Option<String> {
    let at = map.boxes.iter().position(|b| b.selected);
    let next = match at {
        Some(at) if forward => at.checked_add(1),
        Some(at) => at.checked_sub(1),
        // On a folder.
        None => forward.then_some(0),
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
    if session.layout.is_board() {
        return is_on(session, id);
    }
    let node = session.node_index(id);
    !node.is_some_and(|at| folders::only_on_timeline(session, at))
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
