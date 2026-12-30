//! The parts of a program by module ([`FlowLayout::Modules`]), from the
//! outside in: its folders, the parts in one, and one part with those linked
//! to it ([`one_part`]). A program without folders starts with its parts.
//! [`MapView::level`] is the folder or the part the user went into.

use super::super::card::{FlowBorder, FlowCardState, FlowLayout};
use super::super::session::FlowSession;
use super::around::{MAX_CARD_WIDTH, card_box};
use super::nav::MapDirection;
use super::{MapBox, MapBoxKind, MapLayout, MapSizes, MapView, grid, one_part};
use crate::flow::FlowStyle;

/// Cards beside each other.
const COLUMNS: usize = 3;
/// The narrowest a card gets.
const MIN_WIDTH: usize = 16;
/// Columns between two cards, and at both ends of a row.
const GAP: usize = 4;
/// Rows of a folder: its tab and three more.
const FOLDER_ROWS: usize = 4;
/// Rows of the card of a part.
const PART_ROWS: usize = 3;
/// Rows from one row of cards to the next.
const STEP: usize = 6;
/// Free rows over the first cards, and over the one the view goes up to: a
/// folder's tab would look like part of the line over the map.
pub(super) const AIR: usize = 1;
/// Columns at both sides of the open folder.
const BLOCK_EDGE: usize = 1;
/// The first row of the open folder.
const BLOCK_TOP: usize = 1;
/// Rows of the open folder over its cards, the tab included, and under them.
const BLOCK_ROWS: (usize, usize) = (3, 2);

/// What the user went into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    /// The whole program.
    Outer,
    /// A folder.
    Folder(usize),
    /// A part.
    Part(usize),
}

fn is_folder(session: &FlowSession, node: usize) -> bool {
    session.folders.contains(&session.nodes[node].id)
}

/// The folder of the flow that part `node` is in.
fn folder_of(session: &FlowSession, node: usize) -> Option<usize> {
    let folder = session.nodes[node].card.as_ref()?.folder.as_ref()?;
    let folder = session.folders.iter().find(|id| *id == folder)?;
    session.node_index(folder)
}

/// The parts of the flow, whatever folder they are in.
pub(super) fn parts(session: &FlowSession) -> impl Iterator<Item = usize> {
    (0..session.nodes.len()).filter(|node| !is_folder(session, *node))
}

fn parts_in(session: &FlowSession, folder: usize) -> Vec<usize> {
    let in_it = |part: &usize| folder_of(session, *part) == Some(folder);
    parts(session).filter(in_it).collect()
}

/// The folders, then the parts that are in none.
fn outer(session: &FlowSession) -> Vec<usize> {
    let folders = session.folders.iter();
    let folders = folders.filter_map(|id| session.node_index(id));
    let loose = parts(session).filter(|part| folder_of(session, *part).is_none());
    folders.chain(loose).collect()
}

fn level_of(session: &FlowSession, level: Option<&str>) -> Level {
    match level.and_then(|id| session.node_index(id)) {
        None => Level::Outer,
        Some(node) if !is_folder(session, node) => Level::Part(node),
        Some(node) if parts_in(session, node).is_empty() => Level::Outer,
        Some(node) => Level::Folder(node),
    }
}

/// The card of part `node`. The bar of the selected one is colored.
pub(super) fn part_box(
    session: &FlowSession,
    node: usize,
    at: (usize, usize),
    width: usize,
) -> MapBox {
    let mut b = card_box(session, node, at, width);
    b.height = PART_ROWS;
    if let Some(card) = &mut b.card {
        // Its name and whether it changed: the rest is in its explanation.
        card.lines.clear();
        card.label.clear();
        card.border = FlowBorder::None;
    }
    b
}

/// `nodes` in rows of [`COLUMNS`], the first of them in row `top`.
fn in_rows(session: &FlowSession, nodes: &[usize], top: usize, sizes: MapSizes) -> Vec<MapBox> {
    let room = sizes.view.0.saturating_sub((COLUMNS + 1) * GAP);
    let width = (room / COLUMNS).clamp(MIN_WIDTH, MAX_CARD_WIDTH);
    let boxes = nodes.iter().enumerate().map(|(at, node)| {
        let x = GAP + at % COLUMNS * (width + GAP);
        let y = top + at / COLUMNS * STEP;
        if is_folder(session, *node) {
            let mut b = part_box(session, *node, (x, y), width);
            b.height = FOLDER_ROWS;
            if let Some(card) = &mut b.card {
                card.border = FlowBorder::Folder;
            }
            b
        } else {
            // Beside a folder, it is as high as what is under the tab.
            part_box(session, *node, (x, y + FOLDER_ROWS - PART_ROWS), width)
        }
    });
    boxes.collect()
}

fn end_of(boxes: &[MapBox]) -> (usize, usize) {
    let ends = boxes.iter().map(|b| (b.x + b.width, b.y + b.height));
    ends.fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)))
}

/// Selects the first wanted card there is, or the first one.
fn mark(boxes: &mut [MapBox], view: &MapView, session: &FlowSession) {
    let wanted = [view.selected.as_deref(), Some(session.active_node.as_str())];
    let mut wanted = wanted.into_iter().flatten();
    let at = wanted.find_map(|id| boxes.iter().position(|b| b.id == id));
    if let Some(b) = boxes.get_mut(at.unwrap_or(0)) {
        b.selected = true;
    }
}

fn layout_outer(session: &FlowSession, view: &MapView, sizes: MapSizes) -> MapLayout {
    let mut boxes = in_rows(session, &outer(session), AIR, sizes);
    mark(&mut boxes, view, session);
    let (width, height) = end_of(&boxes);
    MapLayout {
        width: width + GAP,
        height,
        boxes,
        ..MapLayout::default()
    }
}

fn layout_folder(
    session: &FlowSession,
    folder: usize,
    view: &MapView,
    sizes: MapSizes,
) -> MapLayout {
    let top = BLOCK_TOP + BLOCK_ROWS.0 - (FOLDER_ROWS - PART_ROWS);
    let mut boxes = in_rows(session, &parts_in(session, folder), top, sizes);
    mark(&mut boxes, view, session);
    let (width, height) = end_of(&boxes);
    let columns = (width + GAP).max(COLUMNS * (MIN_WIDTH + GAP) + GAP);
    let columns = columns.max(sizes.view.0.min(COLUMNS * (MAX_CARD_WIDTH + GAP) + GAP));
    let height = height + BLOCK_ROWS.1;
    let mut block = card_box(
        session,
        folder,
        (BLOCK_EDGE, BLOCK_TOP),
        columns - 2 * BLOCK_EDGE,
    );
    block.height = height - BLOCK_TOP;
    block.kind = MapBoxKind::Open;
    block.card = Some(FlowCardState {
        border: FlowBorder::Folder,
        ..FlowCardState::default()
    });
    MapLayout {
        width: columns,
        // One that fits stays at the top, whatever it holds.
        height: height.max(sizes.view.1),
        boxes,
        block: Some(block),
        ..MapLayout::default()
    }
}

/// The way to card `node` in the program: its folder and itself.
pub(super) fn trail(session: &FlowSession, node: usize) -> Vec<String> {
    let folder = folder_of(session, node).map(|at| &session.nodes[at].title);
    let way = folder.into_iter().chain([&session.nodes[node].title]);
    way.cloned().collect()
}

/// Gives the selected card, and the part the map is of, a colored bar.
fn color_bars(map: &mut MapLayout, is_one: bool) {
    for (at, b) in map.boxes.iter_mut().enumerate() {
        if (b.selected || (is_one && at == 0))
            && let Some(card) = &mut b.card
        {
            card.style = FlowStyle::Info;
        }
    }
}

pub(super) fn layout(session: &FlowSession, view: &MapView, sizes: MapSizes) -> MapLayout {
    let level = level_of(session, view.level.as_deref());
    let mut map = match level {
        Level::Outer => layout_outer(session, view, sizes),
        Level::Folder(folder) => layout_folder(session, folder, view, sizes),
        Level::Part(part) => {
            let selected = view.selected.as_deref();
            one_part::layout(session, part, selected, view.is_under, sizes)
        }
    };
    color_bars(&mut map, matches!(level, Level::Part(_)));
    let at = map.selected().and_then(|b| session.node_index(&b.id));
    map.trail = at.map_or_else(Vec::new, |at| trail(session, at));
    map.level = match level {
        Level::Outer => None,
        Level::Folder(at) | Level::Part(at) => Some(session.nodes[at].title.clone()),
    };
    map.shape = FlowLayout::Modules;
    map
}

impl MapView {
    /// Whether `<CR>` on the selected card of `map` goes somewhere.
    pub(super) fn opens_part(session: &FlowSession, map: &MapLayout) -> bool {
        // The first card of the map of one part is that part.
        let is_itself = !map.captions.is_empty() && map.boxes.first().is_some_and(|b| b.selected);
        let empty = map.selected().and_then(|b| session.node_index(&b.id));
        let empty =
            empty.is_none_or(|at| is_folder(session, at) && parts_in(session, at).is_empty());
        !is_itself && !empty
    }

    /// Goes into the selected folder or part. Returns whether that is
    /// somewhere else.
    pub(super) fn enter_part(&mut self, session: &mut FlowSession, map: &MapLayout) -> bool {
        let Some(node) = map.selected().and_then(|b| session.node_index(&b.id)) else {
            return false;
        };
        if !Self::opens_part(session, map) {
            return false;
        }
        if session.layout == FlowLayout::Grid {
            session.layout = FlowLayout::Modules;
            session.bump_revision();
        }
        let first = if is_folder(session, node) {
            parts_in(session, node)[0]
        } else {
            node
        };
        self.level = Some(session.nodes[node].id.clone());
        self.is_under = false;
        self.reframe();
        let first = session.nodes[first].id.clone();
        let _ = self.select(session, &first);
        true
    }

    /// Goes from a part to its folder, or from a folder to all of them, on
    /// the card the user comes out of. Returns whether there was one.
    pub(super) fn leave_part(&mut self, session: &mut FlowSession) -> bool {
        if session.layout == FlowLayout::Grid {
            return false;
        }
        let (from, to) = match level_of(session, self.level.as_deref()) {
            Level::Outer => return false,
            Level::Folder(folder) => (folder, None),
            Level::Part(part) => (part, folder_of(session, part)),
        };
        self.level = to.map(|folder| session.nodes[folder].id.clone());
        self.is_under = false;
        self.reframe();
        let from = session.nodes[from].id.clone();
        let _ = self.select(session, &from);
        true
    }

    /// Goes to the card toward `direction` on a map by module.
    pub(super) fn toward_part(
        &mut self,
        session: &mut FlowSession,
        direction: MapDirection,
    ) -> Option<bool> {
        let Level::Part(part) = level_of(session, self.level.as_deref()) else {
            return None;
        };
        let to = one_part::toward(
            session,
            part,
            self.selected.as_deref(),
            self.is_under,
            direction,
        );
        let Some((node, is_under)) = to else {
            return Some(false);
        };
        let id = session.nodes[node].id.clone();
        let turned = std::mem::replace(&mut self.is_under, is_under) != is_under;
        Some(self.select(session, &id) || turned)
    }

    /// Tells which of the two cards of a part linked both ways the user
    /// chose, when they clicked map row `row` of `map`.
    pub fn choose_row(&mut self, map: &MapLayout, row: usize) {
        let first = map.boxes.first().filter(|_| !map.captions.is_empty());
        self.is_under = first.is_some_and(|part| row >= part.y + part.height);
    }

    /// The node after the selected one on this screen, or before it.
    pub(super) fn step_part(
        &mut self,
        session: &mut FlowSession,
        map: &MapLayout,
        forward: bool,
    ) -> bool {
        let cards = map.boxes.iter().filter(|b| b.kind != MapBoxKind::More);
        let cards: Vec<_> = cards.collect();
        let at = cards.iter().position(|b| b.selected);
        let next = at.and_then(|at| {
            if forward {
                Some(at + 1)
            } else {
                at.checked_sub(1)
            }
        });
        let Some(next) = next.and_then(|at| cards.get(at)) else {
            return false;
        };
        self.choose_row(map, next.y);
        let id = next.id.clone();
        self.select(session, &id)
    }

    /// Shows node `at` on the kind of screen the user is on: in its folder,
    /// or as the one part. A folder shows among the others.
    pub(super) fn show_part(&mut self, session: &mut FlowSession, at: usize) {
        let is_one = matches!(level_of(session, self.level.as_deref()), Level::Part(_));
        let level = if is_folder(session, at) {
            None
        } else if is_one {
            Some(at)
        } else {
            folder_of(session, at)
        };
        let level = level.map(|at| session.nodes[at].id.clone());
        if level != self.level {
            self.reframe();
        }
        self.level = level;
        self.is_under = false;
        let id = session.nodes[at].id.clone();
        let _ = self.select(session, &id);
    }

    /// Goes from the folders to all parts from above, or back, on the same
    /// part.
    pub(super) fn show_parts_as(&mut self, session: &mut FlowSession, layout: FlowLayout) {
        let selected = self.selected.as_deref().unwrap_or(&session.active_node);
        let at = session.node_index(selected).unwrap_or(0);
        session.layout = layout;
        session.bump_revision();
        self.reframe();
        if layout == FlowLayout::Grid {
            let first = is_folder(session, at)
                .then(|| parts_in(session, at).first().copied())
                .flatten();
            let part = first.or_else(|| parts(session).find(|part| *part == at));
            let part = part.or_else(|| parts(session).next());
            if let Some(id) = part.map(|at| session.nodes[at].id.clone()) {
                let _ = self.select(session, &id);
            }
            return;
        }
        let was_outer = level_of(session, self.level.as_deref()) == Level::Outer;
        let folder = folder_of(session, at).filter(|_| was_outer);
        self.show_part(session, folder.unwrap_or(at));
    }
}

/// Whether the parts of `session` can be seen from above.
pub(super) fn has_places(session: &FlowSession) -> bool {
    parts(session).any(|at| {
        let card = session.nodes[at].card.as_ref();
        card.is_some_and(|card| card.place.is_some())
    })
}

/// Lays out either way to see the parts.
pub(super) fn layout_code(session: &FlowSession, view: &MapView, sizes: MapSizes) -> MapLayout {
    if session.layout == FlowLayout::Grid {
        grid::layout(session, view)
    } else {
        layout(session, view, sizes)
    }
}

#[cfg(test)]
#[path = "modules_tests.rs"]
mod tests;
