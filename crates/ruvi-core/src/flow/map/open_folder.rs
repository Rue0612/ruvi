//! A map that is one open folder ([`FlowBorder::OpenFolder`], decision 0140):
//! the folder fills the view, and the other cards of its map stand inside it
//! in rows, in the order the plugin sent them. A [`FlowBorder::Heading`] is a
//! line across the folder, with the cards that name it under it
//! ([`super::super::card::FlowCardState::under`]).

use super::super::card::{FlowBorder, FlowCardState};
use super::super::session::FlowSession;
use super::around::{MIN_CARD_WIDTH, card_box};
use super::folders::MapFolders;
use super::nav::MapDirection;
use super::{MapBox, MapBoxKind, MapLayout, MapSizes, MapView, folder_row, placed};
use crate::flow::{FlowLayout, FlowStyle};

/// Empty columns at both sides of the folder.
const EDGE: usize = 1;
/// Empty rows over the folder, and under it.
const AIR: usize = 1;
/// Columns from the sides of the folder to its cards.
const PAD: usize = 2;
/// Rows of the folder over its first line: its tab and an empty one.
const HEAD_ROWS: usize = 2;
/// Empty rows between the last card and the end of the folder.
const FOOT_ROWS: usize = 1;
/// Empty columns between two cards.
const COLUMN_GAP: usize = 2;
/// Columns of the narrowest card beside another: a short name and its state
/// fit in one row of it.
const CARD_WIDTH: usize = 28;
/// Empty rows between two rows of cards, without headings and with them.
const ROW_GAPS: (usize, usize) = (2, 1);
/// Columns a heading has before its text, for the bar of a selected one.
const HEADING_BAR: usize = 1;

fn card(session: &FlowSession, node: usize) -> Option<&FlowCardState> {
    session.nodes[node].card.as_ref()
}

fn border(session: &FlowSession, node: usize) -> FlowBorder {
    card(session, node).map_or(FlowBorder::None, |card| card.border)
}

/// The open folder that map `name` is, if it is one.
pub(super) fn of(session: &FlowSession, name: Option<&str>) -> Option<usize> {
    let mut nodes = placed::nodes_on(session, name).into_iter();
    nodes.find(|node| border(session, *node) == FlowBorder::OpenFolder)
}

/// Whether `node` is `folder` itself or one of its headings, and not one of
/// the cards in it.
fn is_frame(session: &FlowSession, node: usize, folder: usize) -> bool {
    node == folder || border(session, node) == FlowBorder::Heading
}

/// Whether the cursor can be on `node`. It skips a folder or a heading that
/// has nothing to do or to answer, unless other folders are around it.
fn is_choosable(session: &FlowSession, node: usize, folder: usize) -> bool {
    let has_use =
        |card: &FlowCardState| card.waits || (card.opens.is_some() && card.opens != card.map);
    !is_frame(session, node, folder)
        || !session.nodes[node].actions.is_empty()
        || card(session, node).is_some_and(has_use)
        || (node == folder && folder_row::holds(session, folder))
}

/// A heading and the cards under it.
struct Group {
    heading: Option<usize>,
    cards: Vec<usize>,
}

/// What stands in `folder`, the cards that are under no heading first.
fn groups(session: &FlowSession, folder: usize) -> Vec<Group> {
    let name = card(session, folder).and_then(|card| card.map.as_deref());
    let nodes = placed::nodes_on(session, name);
    let nodes = nodes.into_iter().filter(|node| *node != folder);
    let (headings, cards): (Vec<_>, Vec<_>) =
        nodes.partition(|node| border(session, *node) == FlowBorder::Heading);
    let headings = headings.into_iter().map(Some);
    let mut groups: Vec<_> = std::iter::once(None)
        .chain(headings)
        .map(|heading| Group {
            heading,
            cards: Vec::new(),
        })
        .collect();
    for node in cards {
        let under = card(session, node).and_then(|card| card.under.as_deref());
        let under = under.and_then(|id| session.node_index(id));
        let at = groups.iter().position(|group| group.heading == under);
        groups[at.unwrap_or(0)].cards.push(node);
    }
    groups.retain(|group| group.heading.is_some() || !group.cards.is_empty());
    groups
}

/// The nodes of map `name` the cursor can be on, from top to bottom, when it
/// is an open folder.
pub(super) fn in_order(session: &FlowSession, name: Option<&str>) -> Option<Vec<usize>> {
    let folder = of(session, name)?;
    let groups = groups(session, folder).into_iter();
    let inside = groups.flat_map(|group| group.heading.into_iter().chain(group.cards));
    let all = std::iter::once(folder).chain(inside);
    Some(
        all.filter(|node| is_choosable(session, *node, folder))
            .collect(),
    )
}

/// The node to start on in map `name`, when it is an open folder: the first
/// that needs the user, else the first card.
pub(super) fn first_to_see(session: &FlowSession, name: Option<&str>) -> Option<usize> {
    let folder = of(session, name)?;
    let nodes = in_order(session, name)?;
    let is_card = |node: &&usize| !is_frame(session, **node, folder);
    let waits = |node: &&usize| card(session, **node).is_some_and(|card| card.waits);
    let warns = |node: &&usize| {
        is_card(node) && card(session, **node).is_some_and(|card| card.style == FlowStyle::Warn)
    };
    let needs = nodes.iter().find(|node| waits(node) || warns(node));
    let first = needs.or_else(|| nodes.iter().find(is_card));
    first.or_else(|| nodes.first()).copied()
}

/// The card to start on for `heading` of an open folder: the first under it
/// that needs the user, else the first. Without cards, the heading itself.
pub(super) fn first_under(session: &FlowSession, heading: usize) -> Option<usize> {
    let name = card(session, heading)?.map.as_deref();
    let folder = of(session, name)?;
    let mut groups = groups(session, folder).into_iter();
    let group = groups.find(|group| group.heading == Some(heading))?;
    let waits = |node: &&usize| card(session, **node).is_some_and(|card| card.waits);
    let needs = group.cards.iter().find(waits);
    let first = needs.or_else(|| group.cards.first()).copied();
    first.or_else(|| is_choosable(session, heading, folder).then_some(heading))
}

/// How many cards stand beside each other in `room` columns, and how wide
/// they are: as many as fit with their whole first row, sharing all the room.
fn columns(room: usize) -> (usize, usize) {
    let room = room + COLUMN_GAP;
    let count = (room / (CARD_WIDTH + COLUMN_GAP)).max(1);
    (count, (room / count).saturating_sub(COLUMN_GAP))
}

/// The box of `node`, the `folder` or a heading, which [`card_box`] makes a
/// card.
fn frame_box(
    session: &FlowSession,
    (node, folder): (usize, usize),
    at: (usize, usize),
    width: usize,
) -> MapBox {
    let mut b = card_box(session, node, at, width);
    b.is_label = !is_choosable(session, node, folder);
    b.height = 1;
    if let Some(card) = &mut b.card {
        card.border = border(session, node);
    }
    b
}

/// The boxes in `folder`, from top to bottom, and the row after the last one.
/// The first one stands at `(left, top)`.
fn place(
    session: &FlowSession,
    folder: usize,
    (left, top): (usize, usize),
    room: usize,
) -> (Vec<MapBox>, usize) {
    let (count, width) = columns(room);
    let groups = groups(session, folder);
    let has_headings = groups.iter().any(|group| group.heading.is_some());
    let gap = if has_headings { ROW_GAPS.1 } else { ROW_GAPS.0 };
    let mut boxes = Vec::new();
    let (mut y, mut end) = (top, top);
    for group in groups {
        if let Some(heading) = group.heading {
            let at = (left - HEADING_BAR, y);
            boxes.push(frame_box(
                session,
                (heading, folder),
                at,
                room + 2 * HEADING_BAR,
            ));
            end = y + 1;
            y = if group.cards.is_empty() {
                end + gap
            } else {
                end
            };
        }
        for row in group.cards.chunks(count) {
            let cards = row.iter().enumerate().map(|(column, node)| {
                let x = left + column * (width + COLUMN_GAP);
                card_box(session, *node, (x, y), width)
            });
            let from = boxes.len();
            boxes.extend(cards);
            let tallest = boxes[from..].iter().map(|b| b.height).max();
            end = y + tallest.unwrap_or(0);
            y = end + gap;
        }
    }
    (boxes, end)
}

/// Selects the first of the nodes the user or the plugin wants that is there.
/// On a heading that the cursor skips, that is what comes after it.
fn mark(map: &mut MapLayout, session: &FlowSession, view: &MapView, first: Option<usize>) {
    let wanted = [view.selected.as_deref(), Some(session.active_node.as_str())];
    let mut wanted = wanted.into_iter().flatten();
    let free = |b: &MapBox| !b.is_label;
    let place = |id: &str| {
        if let Some(block) = map.block.as_ref().filter(|b| b.id == id) {
            return free(block).then_some(None);
        }
        let at = map.boxes.iter().position(|b| b.id == id)?;
        let next = map.boxes[at..].iter().position(free);
        next.map(|next| Some(at + next))
    };
    let at = wanted
        .find_map(place)
        .or_else(|| place(&session.nodes[first?].id));
    let chosen = match at {
        Some(Some(at)) => map.boxes.get_mut(at),
        Some(None) => map.block.as_mut(),
        None => None,
    };
    if let Some(b) = chosen {
        b.selected = true;
    }
}

/// Lays out the map of `folder`.
pub(super) fn layout(
    session: &FlowSession,
    folder: usize,
    view: &MapView,
    sizes: MapSizes,
) -> MapLayout {
    let beside = folder_row::lay_out(session, folder, view.folders, sizes);
    let (folders, left, cols, rows) = beside.map_or_else(
        || (MapFolders::default(), 0, 0, 0),
        |beside| (beside.folders, beside.left, beside.cols, beside.rows),
    );
    let sides = 2 * (EDGE + PAD) + cols;
    let room = sizes.view.0.saturating_sub(sides).max(MIN_CARD_WIDTH);
    let (x, y) = (left + EDGE, rows + AIR);
    let (boxes, end) = place(session, folder, (x + PAD, y + HEAD_ROWS), room);
    // Never smaller than the view, which it fills.
    let height = (end + FOOT_ROWS + AIR).max(sizes.view.1);
    let mut block = frame_box(session, (folder, folder), (x, y), room + 2 * PAD);
    block.kind = MapBoxKind::Open;
    block.height = height - y - AIR;
    let mut map = MapLayout {
        width: room + sides,
        height,
        boxes,
        block: Some(block),
        folders,
        shape: FlowLayout::Around,
        ..MapLayout::default()
    };
    let name = card(session, folder).and_then(|card| card.map.as_deref());
    mark(&mut map, session, view, first_to_see(session, name));
    let is_on = map.is_on_folder();
    let open = map.folders.open;
    if let Some(tab) = map.folders.boxes.get_mut(open) {
        tab.selected = is_on;
    }
    map
}

impl MapLayout {
    /// The open folder that the whole map is, if it is one.
    #[must_use]
    pub fn open_folder(&self) -> Option<&MapBox> {
        let is_one = |card: &FlowCardState| card.border == FlowBorder::OpenFolder;
        let block = self.block.as_ref();
        block.filter(|b| b.card.as_ref().is_some_and(is_one))
    }

    /// The open folder, when map cell `(col, row)` is on its first row and
    /// the cursor can go there. The rest of it is the ground of its cards.
    pub(super) fn folder_at(&self, (col, row): (usize, usize)) -> Option<&MapBox> {
        let folder = self.open_folder().filter(|b| !b.is_label);
        folder.filter(|b| row == b.y && b.holds(col, row))
    }

    /// The rows of the map to keep in the view with the selected one: the
    /// heading over it, and an empty row at each end, where the number of
    /// cards off the screen shows.
    pub(super) fn rows_in_folder(&self, b: &MapBox) -> (usize, usize) {
        let is_first = self.boxes.iter().all(|other| other.y + 1 >= b.y);
        let over = self.boxes.iter().any(|other| other.y + 1 == b.y);
        let top = if is_first {
            0
        } else {
            b.y - usize::from(over) - AIR
        };
        (top, b.y + b.height + FOOT_ROWS - top)
    }
}

/// The node to go to from the selected one toward `direction`: another card
/// of its row, or the nearest one of the next line above or below.
pub(super) fn toward(map: &MapLayout, direction: MapDirection) -> Option<String> {
    let from = map.selected()?;
    let there = |b: &&MapBox| match direction {
        MapDirection::Left => b.y == from.y && b.x < from.x,
        MapDirection::Right => b.y == from.y && b.x > from.x,
        MapDirection::Up => b.y < from.y,
        MapDirection::Down => b.y > from.y,
    };
    let boxes = map.boxes.iter().filter(|b| !b.is_label).filter(there);
    let next = boxes.min_by_key(|b| (b.y.abs_diff(from.y), b.x.abs_diff(from.x)));
    let folder = map.open_folder().filter(|b| !b.is_label && there(b));
    next.or(folder).map(|b| b.id.clone())
}

#[cfg(test)]
#[path = "open_folder_tests.rs"]
mod tests;
