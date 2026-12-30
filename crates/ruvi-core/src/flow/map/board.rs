//! The [`FlowLayout::Columns`] map: a board. The cards of each column stand
//! one under the other, with no links, and the columns share the view's
//! width. The same flow can be seen both ways when its nodes have a column
//! and also a place or edges.

use super::super::card::{FlowBorder, FlowColumnState, FlowLayout};
use super::super::session::FlowSession;
use super::around::{MIN_CARD_WIDTH, card_box};
use super::nav::MapDirection;
use super::{MapBox, MapLayout, MapSizes, MapView, MapZoom, placed};
use crate::flow::FlowStyle;

/// Rows of the headings: an empty one, their text and the line under it. They
/// stay on screen while the cards scroll under them.
pub const BOARD_HEAD_ROWS: usize = 3;
/// Empty rows between the headings and the first cards.
const HEAD_GAP: usize = 1;
/// Empty columns between two columns of cards.
const COLUMN_GAP: usize = 1;
/// Empty rows between two cards.
const ROW_GAP: usize = 1;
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

/// The columns of the board and the nodes in each. A group the flow doesn't
/// list as a column comes after those it does, so no card gets lost.
fn columns(session: &FlowSession) -> Vec<(FlowColumnState, Vec<usize>)> {
    let listed = session.columns.iter().cloned();
    let mut columns: Vec<_> = listed.map(|c| (c, Vec::new())).collect();
    for (index, node) in session.nodes.iter().enumerate() {
        let Some(group) = &node.group else {
            continue;
        };
        if let Some((_, nodes)) = columns.iter_mut().find(|(c, _)| c.label == *group) {
            nodes.push(index);
        } else {
            let column = FlowColumnState {
                label: group.clone(),
                style: FlowStyle::Default,
            };
            columns.push((column, vec![index]));
        }
    }
    columns
}

/// Whether node `id` has a column.
fn is_on(session: &FlowSession, id: &str) -> bool {
    let mut nodes = session.nodes.iter();
    nodes.any(|n| n.id == id && n.group.is_some())
}

/// The width of each of `count` columns: as many as fit are in the view.
fn column_width(count: usize, view: usize) -> usize {
    let room = view + COLUMN_GAP;
    let shown = (room / (MIN_CARD_WIDTH + COLUMN_GAP)).clamp(1, count.max(1));
    (room / shown - COLUMN_GAP).clamp(MIN_CARD_WIDTH, MAX_COLUMN_WIDTH)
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

/// Lays out the board of `session`.
pub(super) fn layout(session: &FlowSession, view: &MapView, sizes: MapSizes) -> MapLayout {
    let columns = columns(session);
    let width = column_width(columns.len(), sizes.view.0);
    let mut map = MapLayout {
        // Never narrower or shorter than the view, which keeps the board at
        // its top left.
        width: sizes.view.0,
        height: sizes.view.1,
        shape: FlowLayout::Columns,
        ..MapLayout::default()
    };
    for (at, (column, nodes)) in columns.into_iter().enumerate() {
        let x = at * (width + COLUMN_GAP);
        let mut y = BOARD_HEAD_ROWS + HEAD_GAP;
        for node in &nodes {
            let mut card = card_box(session, *node, (x, y), width);
            card.height += usize::from(has_top_row(&card));
            y += card.height + ROW_GAP;
            map.height = map.height.max(y - ROW_GAP);
            map.boxes.push(card);
        }
        map.width = map.width.max(x + width);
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

impl FlowSession {
    /// Whether the user can go between the map of this flow and its board:
    /// it has columns, and something that says where cards go on the map.
    #[must_use]
    pub fn has_map_and_board(&self) -> bool {
        let on_a_map = placed::is_placed(self) || !self.edges.is_empty();
        self.layout != FlowLayout::Tree && !self.columns.is_empty() && on_a_map
    }
}

impl MapView {
    /// Shows `session` as its map or as its board, on the same card when both
    /// have it. Returns whether that changed anything.
    pub fn show_as(
        &mut self,
        session: &mut FlowSession,
        layout: FlowLayout,
        sizes: MapSizes,
        view: (usize, usize),
    ) -> bool {
        if session.layout == layout || !session.has_map_and_board() {
            return false;
        }
        let selected = self.selected.clone();
        let selected = selected.unwrap_or_else(|| session.active_node.clone());
        session.layout = layout;
        session.bump_revision();
        self.zoom = MapZoom::default();
        self.level = None;
        self.came.clear();
        self.reframe();
        session.asked = Some(selected);
        let _ = self.follow(session, sizes, view);
        true
    }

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
    session.layout != FlowLayout::Columns || is_on(session, id)
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
