//! An [`FlowLayout::Around`] map whose cards say where they go: on which map
//! ([`FlowCardState::map`]), in which place of it ([`FlowCardState::place`])
//! and which map they open ([`FlowCardState::opens`]). A card stays in its
//! place whatever happens to the others.

use std::collections::{BTreeMap, BTreeSet};

use super::super::card::{FlowBorder, FlowCardState, FlowLayout, FlowPlace};
use super::super::session::FlowSession;
use super::around::{ROWS, around_slot, behind, card_box, card_rows, row_step};
use super::columns::Columns;
use super::follow::way_to;
use super::{
    MapLayout, MapLink, MapSizes, MapStep, MapView, MapZoom, afar, folder_row, folders, open_folder,
};
use crate::flow::FlowStyle;

/// The middle of a map.
const MIDDLE: FlowPlace = FlowPlace { column: 0, row: 0 };
/// Free columns and rows round the outer map, where a line can go round its
/// cards.
const LANE: usize = 4;

fn card(session: &FlowSession, node: usize) -> Option<&FlowCardState> {
    session.nodes[node].card.as_ref()
}

/// Whether any card of `session` says where it goes.
pub(super) fn is_placed(session: &FlowSession) -> bool {
    let cards = session.nodes.iter().filter_map(|n| n.card.as_ref());
    let mut cards = cards;
    !session.folders.is_empty()
        || cards.any(|c| {
            let is_open = c.border == FlowBorder::OpenFolder;
            is_open || c.map.is_some() || c.place.is_some() || c.opens.is_some()
        })
}

/// The nodes on map `name`; `None` is the outer one.
pub(super) fn nodes_on(session: &FlowSession, name: Option<&str>) -> Vec<usize> {
    let on = |n: &usize| card(session, *n).and_then(|c| c.map.as_deref()) == name;
    let nodes = (0..session.nodes.len()).filter(on);
    nodes
        .filter(|n| !folders::only_on_timeline(session, *n))
        .collect()
}

/// Whether map `name` has cards.
pub(super) fn exists(session: &FlowSession, name: Option<&str>) -> bool {
    !nodes_on(session, name).is_empty()
}

/// The map that node `id` opens, when it has cards.
pub(super) fn opened_by<'a>(session: &'a FlowSession, id: &str) -> Option<&'a str> {
    let opens = card(session, session.node_index(id)?)?.opens.as_deref()?;
    exists(session, Some(opens)).then_some(opens)
}

/// Whether node `at` opens the map it is on: on a board that is the way to
/// it, and on the map there is nothing to enter.
pub(super) fn opens_its_own(session: &FlowSession, at: usize) -> bool {
    card(session, at).is_some_and(|c| c.opens.is_some() && c.opens == c.map)
}

/// The nodes of map `name`, each in its place. One without a place, or whose
/// place is taken, gets the free one nearest to the middle.
pub(super) fn cards_of(session: &FlowSession, name: Option<&str>) -> Vec<(usize, FlowPlace)> {
    let nodes = nodes_on(session, name);
    let mut taken = BTreeSet::new();
    let mut placed = BTreeMap::new();
    for &node in &nodes {
        if let Some(place) = card(session, node).and_then(|c| c.place)
            && taken.insert(place)
        {
            placed.insert(node, place);
        }
    }
    let near = (0..).map(|index| {
        let (column, row) = around_slot(index);
        let small = |n: isize| i16::try_from(n).unwrap_or(i16::MAX);
        FlowPlace {
            column: small(column),
            row: small(row),
        }
    });
    let mut free = std::iter::once(MIDDLE)
        .chain(near)
        .filter(|place| !taken.contains(place));
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        let place = placed.get(&node).copied().or_else(|| free.next());
        out.push((node, place.unwrap_or(MIDDLE)));
    }
    out
}

/// The node to start on in map `name`: the first that needs attention, else
/// the one in the middle.
pub(super) fn first_to_see(session: &FlowSession, name: Option<&str>) -> Option<String> {
    if let Some(first) = open_folder::first_to_see(session, name) {
        return Some(session.nodes[first].id.clone());
    }
    let cards = cards_of(session, name);
    let waits = |n: usize| card(session, n).is_some_and(|c| c.style == FlowStyle::Warn);
    let around = cards.iter().find(|(n, at)| *at != MIDDLE && waits(*n));
    let middle = || cards.iter().find(|(_, at)| *at == MIDDLE);
    let first = around.or_else(middle).or_else(|| cards.first());
    first.map(|(n, _)| session.nodes[*n].id.clone())
}

/// The boxes and links of map `name`, with nothing selected, and the index of
/// the card in its middle.
fn whole(
    session: &FlowSession,
    name: Option<&str>,
    sizes: MapSizes,
    from_afar: bool,
) -> (MapLayout, Option<usize>) {
    let cards = cards_of(session, name);
    let middle = cards.iter().position(|(_, at)| *at == MIDDLE);
    let links = links(session, &cards, middle);
    let to_middle: BTreeSet<_> = links.iter().filter(|l| l.tree).collect_ends();
    // Room outside the cards for a line between two that are not the middle.
    let lane = if name.is_none() && links.iter().any(|l| !l.tree) {
        LANE
    } else {
        0
    };
    let linked = links.iter().collect_ends();
    let beyond = linked.difference(&to_middle).map(|&at| cards[at].0);
    let columns = Columns::new(&cards, &beyond.collect(), sizes.view.0, from_afar, lane);
    let lane = columns.lane;
    let rows = |(n, _): &(usize, FlowPlace)| card_rows(session, *n);
    let tallest = cards.iter().map(rows).max().unwrap_or(1);
    let above = cards.iter().map(|(_, at)| at.row.unsigned_abs()).max();
    let above = usize::from(above.unwrap_or(0));
    let step = if from_afar && 2 * above + 1 > ROWS {
        tallest + 1
    } else {
        row_step(tallest, sizes)
    };
    let boxes = cards.iter().map(|(n, at)| {
        let (x, width) = columns.of(at.column);
        let row = above.saturating_add_signed(isize::from(at.row));
        let y = lane + row * step + (tallest - card_rows(session, *n)) / 2;
        let mut b = card_box(session, *n, (x, y), width);
        if from_afar {
            afar::shorten(&mut b);
        }
        b
    });
    let map = MapLayout {
        width: columns.width() + lane,
        height: 2 * above * step + tallest + 2 * lane,
        boxes: boxes.collect(),
        links,
        shape: FlowLayout::Around,
        from_afar,
        middle: middle.map(|_| (columns.view_middle(), lane + above * step + tallest / 2)),
        ..MapLayout::default()
    };
    (map, middle)
}

trait CollectEnds {
    /// The cards at both ends of these links.
    fn collect_ends(self) -> BTreeSet<usize>;
}

impl<'a, I: Iterator<Item = &'a MapLink>> CollectEnds for I {
    fn collect_ends(self) -> BTreeSet<usize> {
        self.flat_map(|link| [link.from, link.to]).collect()
    }
}

/// The edges between two of `cards`. Those of the middle one are the tree.
fn links(
    session: &FlowSession,
    cards: &[(usize, FlowPlace)],
    middle: Option<usize>,
) -> Vec<MapLink> {
    let at: BTreeMap<&str, usize> = cards
        .iter()
        .enumerate()
        .map(|(at, (n, _))| (session.nodes[*n].id.as_str(), at))
        .collect();
    let link = |edge: &crate::flow::FlowEdgeState| {
        let (from, to) = (*at.get(edge.from.as_str())?, *at.get(edge.to.as_str())?);
        (from != to).then(|| MapLink {
            // From the middle out, so that its links share their lines.
            from: if Some(to) == middle { to } else { from },
            to: if Some(to) == middle { from } else { to },
            tree: [Some(from), Some(to)].contains(&middle),
            label: edge.label.clone(),
            style: edge.style,
            dimmed: false,
        })
    };
    session.edges.iter().filter_map(link).collect()
}

/// Lays out the map `view` is on. With a card selected that reaches the
/// middle only through others, only it, those and the middle show.
pub(super) fn layout(session: &FlowSession, view: &MapView, sizes: MapSizes) -> MapLayout {
    let level = view.level.as_deref();
    let level = level.filter(|name| exists(session, Some(name)));
    if let Some(folder) = open_folder::of(session, level) {
        let mut map = open_folder::layout(session, folder, view, sizes);
        // The folders around one that has them say where the user is.
        if level.is_some() && map.folders.boxes.is_empty() {
            map.trail = trail_to(session, view);
            map.level = map.trail.last().cloned();
        }
        return map;
    }
    let from_afar = view.zoom == MapZoom::Groups;
    let (mut map, middle) = whole(session, level, sizes, from_afar);
    let selected = [view.selected.as_deref(), Some(session.active_node.as_str())];
    let mut wanted = selected.into_iter().flatten();
    let at = wanted.find_map(|id| map.boxes.iter().position(|b| b.id == id));
    if let Some(b) = map.boxes.get_mut(at.or(middle).unwrap_or(0)) {
        b.selected = true;
    }
    if level.is_some()
        && let Some(came) = view.came.last()
    {
        let (outer, _) = whole(session, came.map.as_deref(), sizes, false);
        map.behind = middle
            .zip(outer.find(&came.card))
            .map_or_else(Vec::new, |(here, there)| {
                behind(&map.boxes[here], there, &outer)
            });
        map.trail = trail_to(session, view);
        map.level = map.trail.last().cloned();
    }
    // On the outer map the cursor hides nothing: every card stays within
    // reach.
    if level.is_some() {
        only_what_it_shares(&mut map, middle);
    }
    map
}

/// The title of the card in the middle of the map of `step`, or of the open
/// folder that it is.
fn title_of(session: &FlowSession, step: &MapStep) -> Option<String> {
    if let Some(folder) = open_folder::of(session, step.map.as_deref()) {
        return Some(session.nodes[folder].title.clone());
    }
    let cards = cards_of(session, step.map.as_deref());
    let (node, _) = cards.iter().find(|(_, at)| *at == MIDDLE)?;
    Some(session.nodes[*node].title.clone())
}

/// The titles in the middle of each map on the way to the one `view` is on,
/// itself last.
pub(super) fn trail_to(session: &FlowSession, view: &MapView) -> Vec<String> {
    let step = MapStep {
        map: view.level.clone(),
        card: String::new(),
    };
    let steps = view.came.iter().chain([&step]);
    steps.filter_map(|step| title_of(session, step)).collect()
}

/// Leaves out what the selected card has nothing to do with, when it is one
/// that reaches the middle only through others.
fn only_what_it_shares(map: &mut MapLayout, middle: Option<usize>) {
    let Some(selected) = map.boxes.iter().position(|b| b.selected) else {
        return;
    };
    let of_it = |l: &&MapLink| l.from == selected || l.to == selected;
    let mine: Vec<_> = map.links.iter().filter(of_it).collect();
    if mine.is_empty() || Some(selected) == middle || mine.iter().any(|l| l.tree) {
        return;
    }
    let mut keep = mine.into_iter().collect_ends();
    keep.extend(middle);
    let mut moved = BTreeMap::new();
    let mut boxes = Vec::with_capacity(keep.len());
    for (at, b) in std::mem::take(&mut map.boxes).into_iter().enumerate() {
        if keep.contains(&at) {
            moved.insert(at, boxes.len());
            boxes.push(b);
        }
    }
    map.boxes = boxes;
    let links = std::mem::take(&mut map.links).into_iter();
    map.links = links
        .filter_map(|link| {
            let (from, to) = (*moved.get(&link.from)?, *moved.get(&link.to)?);
            Some(MapLink { from, to, ..link })
        })
        .collect();
}

impl MapView {
    /// Goes to the map the selected card opens. One the user came through is
    /// gone back to. Returns whether there was one.
    pub(super) fn enter_placed(&mut self, session: &mut FlowSession, card: &str) -> bool {
        let Some(name) = opened_by(session, card).map(str::to_owned) else {
            return false;
        };
        let is_board = session.layout.is_board();
        let node = session.node_index(card);
        let own = node.filter(|node| opens_its_own(session, *node));
        if self.level.as_ref() == Some(&name) && (own.is_none() || !is_board) {
            return false;
        }
        let first = own.and_then(|node| open_folder::first_under(session, node));
        let first = first.map(|node| session.nodes[node].id.clone());
        let first = first.or_else(|| first_to_see(session, Some(&name)));
        let known = |step: &MapStep| step.map.as_ref() == Some(&name);
        if let Some(at) = self.came.iter().position(known) {
            self.came.truncate(at + 1);
            return self.leave_placed(session);
        }
        if is_board {
            // A board shows no map of its own for a card: the map does.
            session.layout = FlowLayout::Around;
            session.bump_revision();
            self.came = way_to(session, &name);
            self.level = Some(name);
        } else {
            self.came.push(MapStep {
                map: self.level.replace(name),
                card: card.to_owned(),
            });
        }
        self.reframe();
        first.is_none_or(|first| self.select(session, &first)) || self.level.is_some()
    }

    /// Goes back to the map the user came from, on the card that led here.
    /// Returns whether there was one.
    pub(super) fn leave_placed(&mut self, session: &mut FlowSession) -> bool {
        while let Some(step) = self.came.pop() {
            if !exists(session, step.map.as_deref()) {
                continue;
            }
            let on_it = nodes_on(session, step.map.as_deref());
            let card = session.node_index(&step.card);
            let card = card.filter(|n| on_it.contains(n)).map(|_| step.card);
            let card = card.or_else(|| first_to_see(session, step.map.as_deref()));
            self.level = step.map;
            self.reframe();
            // The wider board has the selected card too.
            let card = card.filter(|_| !session.layout.is_board());
            if let Some(card) = card {
                let _ = self.select(session, &card);
            }
            return true;
        }
        self.level.take().is_some()
    }

    /// Goes to the outer map, on the card in its middle, or at the top of an
    /// open folder.
    pub(super) fn whole_placed(&mut self, session: &mut FlowSession) {
        // The folder the user is in, among those that stay on screen.
        let root = match self.came.first() {
            Some(step) => step.map.clone(),
            None => self.level.clone(),
        };
        self.level = root.filter(|map| folder_row::root(session, Some(map)).is_some());
        self.came.clear();
        self.reframe();
        let nodes = open_folder::in_order(session, self.level.as_deref());
        let first = nodes.map(|nodes| nodes.first().copied());
        let first = first.unwrap_or_else(|| {
            let mut cards = cards_of(session, None).into_iter();
            cards.find(|(_, at)| *at == MIDDLE).map(|(n, _)| n)
        });
        if let Some(id) = first.map(|n| session.nodes[n].id.clone()) {
            let _ = self.select(session, &id);
        }
    }

    /// Shows the map from afar. Returns whether it did not before.
    pub(super) fn go_afar(&mut self) -> bool {
        self.reframe();
        std::mem::replace(&mut self.zoom, MapZoom::Groups) != MapZoom::Groups
    }

    /// Selects the next card of this map in the order the flow lists them,
    /// or the previous one.
    pub(super) fn step_placed(&mut self, session: &mut FlowSession, forward: bool) -> bool {
        let level = self.level.as_deref();
        let nodes = open_folder::in_order(session, level);
        let nodes = nodes.unwrap_or_else(|| nodes_on(session, level));
        let selected = self.selected.as_deref();
        let selected = selected.unwrap_or(session.active_node.as_str());
        let at = nodes.iter().position(|n| session.nodes[*n].id == selected);
        let next = match (at, forward) {
            (Some(at), true) => Some(at + 1),
            (Some(at), false) => at.checked_sub(1),
            (None, _) => Some(0),
        };
        let id = next.and_then(|at| nodes.get(at));
        let id = id.map(|n| session.nodes[*n].id.clone());
        id.is_some_and(|id| self.select(session, &id))
    }
}

#[cfg(test)]
#[path = "placed_tests.rs"]
pub(super) mod tests;
