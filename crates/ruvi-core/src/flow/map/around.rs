//! The [`FlowLayout::Around`] map: a hub (a node no edge reaches) in the
//! middle and its nodes around it, in cards of one width.
//!
//! With several hubs, the whole map gives each one a column, with its nodes
//! above and below it. Entering a hub shows it alone, with its nodes around.

use super::super::card::{FlowBorder, FlowLayout};
use super::super::session::FlowSession;
use super::{MapBox, MapBoxKind, MapLayout, MapLink, MapShape, MapSizes, MapView};
use crate::flow::{FlowEdgeState, FlowStyle};

/// Columns of cards around one hub.
const COLUMNS: usize = 3;
/// Empty columns between two columns of cards, where the links run.
pub const CARD_COLUMN_GAP: usize = match option_env!("COLGAP") { Some(_) => 6, None => 4 };
/// The widest a card gets.
pub(super) const MAX_CARD_WIDTH: usize = 30;
/// The narrowest a card gets; a narrower view scrolls.
pub(super) const MIN_CARD_WIDTH: usize = 20;
/// Empty rows between two rows of cards, as many as fit.
const ROW_GAPS: (usize, usize) = match option_env!("COLGAP") { Some(_) => (3, 4), None => (1, 3) };
/// Rows of cards that should fit in the view.
pub(super) const ROWS: usize = 3;

/// Column and row of a card, counted from the hub.
type Slot = (isize, isize);

/// The eight slots next to a hub, in the order its nodes take them.
const NEAR: [Slot; 8] = [
    (0, -1),
    (1, 0),
    (0, 1),
    (-1, 0),
    (1, -1),
    (1, 1),
    (-1, -1),
    (-1, 1),
];
/// The slots of each further pair of rows. The middle column stays free:
/// the link to it would run behind a card.
const FAR_COLUMNS: [isize; 2] = [1, -1];

/// The slot of the `index`-th node around a hub shown alone.
pub(super) fn around_slot(index: usize) -> Slot {
    if let Some(slot) = NEAR.get(index) {
        return *slot;
    }
    let far = index - NEAR.len();
    let column = FAR_COLUMNS[far / 2 % FAR_COLUMNS.len()];
    let ring = 2 + far / (2 * FAR_COLUMNS.len());
    (column, stacked(far % 2, ring))
}

/// The slot of the `index`-th node of a hub in the column of the hub: above,
/// below, above that and so on.
fn column_slot(index: usize) -> Slot {
    (0, stacked(index % 2, 1 + index / 2))
}

/// `ring` rows above the hub on side 0, below it on the other.
fn stacked(side: usize, ring: usize) -> isize {
    let rows = ring.cast_signed();
    if side == 0 { -rows } else { rows }
}

/// The first edge that reaches `node`, which says where it belongs.
fn parent_edge(session: &FlowSession, node: usize) -> Option<&FlowEdgeState> {
    let id = &session.nodes[node].id;
    session.edges.iter().find(|e| e.to == *id && e.from != *id)
}

/// Where the first edge that reaches `node` comes from.
fn parent(session: &FlowSession, node: usize) -> Option<usize> {
    session.node_index(&parent_edge(session, node)?.from)
}

/// The hub `node` belongs to: the node at the start of its edges. In a loop
/// it is the first one listed.
fn hub_of(session: &FlowSession, node: usize) -> usize {
    let mut walked = Vec::new();
    let mut at = node;
    while let Some(from) = parent(session, at) {
        walked.push(at);
        if let Some(start) = walked.iter().position(|&n| n == from) {
            return walked[start..].iter().copied().min().unwrap_or(from);
        }
        at = from;
    }
    at
}

/// The hubs of `session`, each with its nodes, in the order they are listed.
fn hubs(session: &FlowSession) -> Vec<(usize, Vec<usize>)> {
    let mut hubs: Vec<(usize, Vec<usize>)> = Vec::new();
    let owners: Vec<usize> = (0..session.nodes.len())
        .map(|node| hub_of(session, node))
        .collect();
    for (node, &hub) in owners.iter().enumerate() {
        if node == hub {
            hubs.push((hub, Vec::new()));
        }
    }
    for (node, &hub) in owners.iter().enumerate() {
        if node != hub
            && let Some((_, nodes)) = hubs.iter_mut().find(|(h, _)| *h == hub)
        {
            nodes.push(node);
        }
    }
    hubs
}

/// The id of the hub that node `id` belongs to.
pub(super) fn hub_id(session: &FlowSession, id: &str) -> Option<String> {
    let hub = hub_of(session, session.node_index(id)?);
    Some(session.nodes[hub].id.clone())
}

/// Whether the map has more than one hub, so a hub has a map of its own.
pub(super) fn has_levels(session: &FlowSession) -> bool {
    hubs(session).len() > 1
}

/// The node to start on in the map of hub `id`: the first that needs
/// attention, else the hub.
pub(super) fn first_to_see(session: &FlowSession, id: &str) -> String {
    let waits = |n: &&crate::flow::FlowNodeState| {
        let card = n.card.as_ref();
        n.id != id
            && card.is_some_and(|c| c.style == FlowStyle::Warn)
            && hub_id(session, &n.id).as_deref() == Some(id)
    };
    let found = session.nodes.iter().find(waits);
    found.map_or_else(|| id.to_owned(), |n| n.id.clone())
}

/// Rows of a card: its title and lines, inside the border if it has one, or
/// under the tab of a folder.
pub(super) fn card_rows(session: &FlowSession, node: usize) -> usize {
    let card = session.nodes[node].card.as_ref();
    let frame = match card.map(|c| c.border) {
        None | Some(FlowBorder::None) => 0,
        Some(FlowBorder::Folder) => 1,
        Some(_) => 2,
    };
    1 + card.map_or(0, |c| c.lines.len()) + frame
}

/// The cards of `hubs`, each with its slot, and the links from hub to node
/// as indices into them.
fn arrange(hubs: &[(usize, Vec<usize>)]) -> Arranged {
    let slot: fn(usize) -> Slot = if hubs.len() == 1 {
        around_slot
    } else {
        column_slot
    };
    let (mut cards, mut links) = (Vec::new(), Vec::new());
    for (column, (hub, nodes)) in hubs.iter().enumerate() {
        let at = cards.len();
        cards.push((*hub, (column.cast_signed(), 0)));
        for (index, node) in nodes.iter().enumerate() {
            let (x, y) = slot(index);
            links.push((at, cards.len()));
            cards.push((*node, (column.cast_signed() + x, y)));
        }
    }
    Arranged { cards, links }
}

struct Arranged {
    cards: Vec<(usize, Slot)>,
    links: Vec<(usize, usize)>,
}

/// Lays the map of `session` out as `view` shows it.
pub(super) fn layout(session: &FlowSession, view: &MapView, sizes: MapSizes) -> MapLayout {
    let hubs = hubs(session);
    let level = view.level.as_deref();
    let entered = level
        .filter(|_| hubs.len() > 1)
        .and_then(|id| hubs.iter().find(|(hub, _)| session.nodes[*hub].id == id));
    let shown: &[(usize, Vec<usize>)] = entered.map_or(&hubs[..], std::slice::from_ref);
    let arranged = arrange(shown);
    let mut map = place(session, &arranged.cards, shown.len() == 1, sizes);
    map.links = links(session, &arranged);
    if shown.len() > 1 {
        // In one column they would run behind the cards between them.
        map.links.retain(|link| link.tree);
    }
    if let Some((hub, _)) = entered {
        map.level = Some(session.nodes[*hub].title.clone());
        let whole = place(session, &arrange(&hubs).cards, false, sizes);
        let there = whole.find(&session.nodes[*hub].id);
        if let Some((here, there)) = map.boxes.first().zip(there) {
            map.behind = behind(here, there, &whole);
        }
    }
    let selected = view.selected.as_deref();
    let at = [selected, Some(session.active_node.as_str())]
        .into_iter()
        .flatten()
        .find_map(|id| map.boxes.iter().position(|b| b.id == id));
    if let Some(b) = map.boxes.get_mut(at.unwrap_or(0)) {
        b.selected = true;
    }
    map
}

/// The links of the shown cards: from each hub to its nodes, in the style of
/// the edge that reaches the node, then the other edges between two cards.
fn links(session: &FlowSession, shown: &Arranged) -> Vec<MapLink> {
    let link = |(from, to), tree, edge: Option<&FlowEdgeState>| MapLink {
        from,
        to,
        tree,
        label: edge.and_then(|e| e.label.clone()),
        style: edge.map_or(FlowStyle::Default, |e| e.style),
        dimmed: false,
    };
    let to_hub = shown.links.iter().map(|&(from, to)| {
        let edge = parent_edge(session, shown.cards[to].0);
        link((from, to), true, edge)
    });
    let card = |id: &str| {
        let node = session.node_index(id)?;
        shown.cards.iter().position(|(n, _)| *n == node)
    };
    let others = session.edges.iter().filter_map(|edge| {
        let (from, to) = (card(&edge.from)?, card(&edge.to)?);
        let known = |&(a, b): &(usize, usize)| (a, b) == (from, to) || (a, b) == (to, from);
        let new = from != to && !shown.links.iter().any(known);
        new.then(|| link((from, to), false, Some(edge)))
    });
    to_hub.chain(others).collect()
}

/// The cards of `whole` as seen behind another map: the middle of its card
/// `there` is in the same place as the middle of `here`.
pub(super) fn behind(here: &MapBox, there: &MapBox, whole: &MapLayout) -> Vec<MapShape> {
    let middle = |b: &MapBox| (b.x + b.width / 2, b.middle_row());
    let (here, there) = (middle(here), middle(there));
    let moved = |at: usize, here: usize, there: usize| {
        at.cast_signed() + here.cast_signed() - there.cast_signed()
    };
    let shapes = whole.boxes.iter().map(|b| MapShape {
        x: moved(b.x, here.0, there.0),
        y: moved(b.y, here.1, there.1),
        width: b.width,
        height: b.height,
    });
    shapes.collect()
}

/// From one row of cards to the next, for cards up to `tallest` rows.
pub(super) fn row_step(tallest: usize, sizes: MapSizes) -> usize {
    let spare = sizes.view.1.saturating_sub(tallest * ROWS) / (ROWS - 1);
    tallest + spare.clamp(ROW_GAPS.0, ROW_GAPS.1)
}

/// The card of `node`, with its corner at `(x, y)`.
pub(super) fn card_box(
    session: &FlowSession,
    node: usize,
    (x, y): (usize, usize),
    width: usize,
) -> MapBox {
    let state = &session.nodes[node];
    MapBox {
        id: state.id.clone(),
        title: state.title.clone(),
        body: Vec::new(),
        kind: MapBoxKind::Node(state.kind),
        x,
        y,
        width,
        height: card_rows(session, node),
        selected: false,
        dimmed: false,
        card: Some(state.card.clone().unwrap_or_default()),
    }
}

/// Turns slots into cells. A hub shown `alone` stays in the middle whatever
/// is around it, so it doesn't move when a node comes or goes.
fn place(
    session: &FlowSession,
    placed: &[(usize, Slot)],
    alone: bool,
    sizes: MapSizes,
) -> MapLayout {
    let columns = placed.iter().map(|(_, (x, _))| *x);
    let (first, last) = if alone {
        (-1, 1)
    } else {
        (0, columns.max().unwrap_or(0))
    };
    let above = placed.iter().map(|(_, (_, y))| y.unsigned_abs()).max();
    let above = above.unwrap_or(0);
    let gaps = CARD_COLUMN_GAP * (COLUMNS - 1);
    let width = (sizes.view.0.saturating_sub(gaps) / COLUMNS).clamp(MIN_CARD_WIDTH, MAX_CARD_WIDTH);
    let tallest = placed.iter().map(|(n, _)| card_rows(session, *n)).max();
    let tallest = tallest.unwrap_or(1);
    let row_step = row_step(tallest, sizes);
    let column_step = width + CARD_COLUMN_GAP;
    let boxes = placed.iter().map(|(n, (x, y))| {
        let row = y.saturating_add_unsigned(above).unsigned_abs();
        let at = (
            (x - first).unsigned_abs() * column_step,
            row * row_step + (tallest - card_rows(session, *n)) / 2,
        );
        card_box(session, *n, at, width)
    });
    MapLayout {
        width: (last - first).unsigned_abs() * column_step + width,
        height: 2 * above * row_step + tallest,
        boxes: boxes.collect(),
        shape: FlowLayout::Around,
        ..MapLayout::default()
    }
}

#[cfg(test)]
#[path = "around_tests.rs"]
mod tests;
