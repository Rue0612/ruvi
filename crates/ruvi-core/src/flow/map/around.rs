//! The [`FlowLayout::Around`] map: a hub (a node no edge reaches) in the
//! middle and its nodes around it, in cards of one width.
//!
//! With several hubs, the whole map gives each one a column, with its nodes
//! above and below it. Entering a hub shows it alone, with its nodes around.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use super::super::card::{FlowBorder, FlowCardState, FlowLayout};
use super::super::session::FlowSession;
use super::{MapBox, MapBoxKind, MapLayout, MapLink, MapShape, MapSizes, MapView};
use crate::flow::{FlowEdgeState, FlowStyle};

thread_local! {
    static LAYOUT_CALLS: Cell<usize> = const { Cell::new(0) };
}

/// Number of [`FlowLayout::Around`] layouts computed on the current thread.
#[must_use]
pub fn around_layout_calls() -> usize {
    LAYOUT_CALLS.with(Cell::get)
}

/// Columns of cards around one hub.
const COLUMNS: usize = 3;
/// Empty columns between two columns of cards, where the links run.
pub const CARD_COLUMN_GAP: usize = 4;
/// The widest a card gets.
pub(super) const MAX_CARD_WIDTH: usize = 30;
/// The narrowest a card gets; a narrower view scrolls.
pub(super) const MIN_CARD_WIDTH: usize = 20;
/// Empty rows between two rows of cards, as many as fit.
const ROW_GAPS: (usize, usize) = (1, 3);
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

/// Indexed hub ownership for a [`FlowSession`], built in `O(N + E)` time.
struct AroundIndex<'a> {
    id_to_index: HashMap<&'a str, usize>,
    parent_edges: Vec<Option<&'a FlowEdgeState>>,
    owners: Vec<usize>,
}

impl<'a> AroundIndex<'a> {
    fn build(session: &'a FlowSession) -> Self {
        let count = session.nodes.len();
        let mut id_to_index = HashMap::with_capacity(count);
        for (i, node) in session.nodes.iter().enumerate() {
            id_to_index.entry(node.id.as_str()).or_insert(i);
        }
        let mut parent_edges = vec![None; count];
        let mut parents = vec![None; count];
        for edge in &session.edges {
            if edge.from == edge.to {
                continue;
            }
            if let Some(&to) = id_to_index.get(edge.to.as_str())
                && parent_edges[to].is_none()
            {
                parent_edges[to] = Some(edge);
                parents[to] = id_to_index.get(edge.from.as_str()).copied();
            }
        }
        let owners = resolve_owners(&parents);
        Self {
            id_to_index,
            parent_edges,
            owners,
        }
    }

    fn hubs(&self) -> Vec<(usize, Vec<usize>)> {
        let mut hubs: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut hub_slot = vec![None; self.owners.len()];
        for (node, &hub) in self.owners.iter().enumerate() {
            if node == hub {
                hub_slot[hub] = Some(hubs.len());
                hubs.push((hub, Vec::new()));
            }
        }
        for (node, &hub) in self.owners.iter().enumerate() {
            if node != hub
                && let Some(slot) = hub_slot[hub]
            {
                hubs[slot].1.push(node);
            }
        }
        hubs
    }
}

/// Resolves every node's owning hub in `O(N)` time by memoizing ancestor walks
/// and breaking cycles on the smallest node index in the cycle.
fn resolve_owners(parents: &[Option<usize>]) -> Vec<usize> {
    let count = parents.len();
    let mut resolved: Vec<Option<usize>> = vec![None; count];
    let mut visit_pos: Vec<Option<usize>> = vec![None; count];
    let mut walked = Vec::new();
    for start in 0..count {
        if resolved[start].is_some() {
            continue;
        }
        walked.clear();
        let mut at = start;
        let owner = loop {
            if let Some(owner) = resolved[at] {
                break owner;
            }
            if let Some(cycle_start) = visit_pos[at] {
                break walked[cycle_start..].iter().copied().min().unwrap_or(at);
            }
            visit_pos[at] = Some(walked.len());
            walked.push(at);
            match parents[at] {
                Some(parent) => at = parent,
                None => break at,
            }
        };
        for &node in &walked {
            resolved[node] = Some(owner);
            visit_pos[node] = None;
        }
    }
    resolved
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect()
}

/// The id of the hub that node `id` belongs to.
pub(super) fn hub_id(session: &FlowSession, id: &str) -> Option<String> {
    let index = AroundIndex::build(session);
    let node = *index.id_to_index.get(id)?;
    let hub = index.owners[node];
    Some(session.nodes[hub].id.clone())
}

/// The node to start on in the map of hub `id`: the first that needs
/// attention, else the hub.
pub(super) fn first_to_see(session: &FlowSession, id: &str) -> String {
    let index = AroundIndex::build(session);
    let found = session.nodes.iter().enumerate().find(|&(i, n)| {
        let card = n.card.as_ref();
        n.id != id
            && card.is_some_and(|c| c.style == FlowStyle::Warn)
            && session.nodes[index.owners[i]].id == id
    });
    found.map_or_else(|| id.to_owned(), |(_, n)| n.id.clone())
}

/// Rows of a card: its title and lines, inside the border if it has one, or
/// under the tab of a folder.
pub(super) fn card_rows(session: &FlowSession, node: usize) -> usize {
    let card = session.nodes[node].card.as_ref();
    let frame = match card.map(|c| c.border) {
        None | Some(FlowBorder::None | FlowBorder::OpenFolder | FlowBorder::Heading) => 0,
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
    LAYOUT_CALLS.with(|c| c.set(c.get() + 1));
    let index = AroundIndex::build(session);
    let hubs = index.hubs();
    let level = view.level.as_deref();
    let entered = level
        .filter(|_| hubs.len() > 1)
        .and_then(|id| hubs.iter().find(|(hub, _)| session.nodes[*hub].id == id));
    let shown: &[(usize, Vec<usize>)] = entered.map_or(&hubs[..], std::slice::from_ref);
    let arranged = arrange(shown);
    let mut map = place(session, &arranged.cards, shown.len() == 1, sizes);
    map.links = links(session, &arranged, &index);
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
    let selected_idx = at.unwrap_or(0);
    if let Some(b) = map.boxes.get_mut(selected_idx) {
        b.selected = true;
    }
    map.can_enter_hub = entered.is_none()
        && hubs.len() > 1
        && arranged
            .cards
            .get(selected_idx)
            .is_some_and(|&(n, _)| session.nodes[index.owners[n]].id == session.nodes[n].id);
    map
}

/// The links of the shown cards: from each hub to its nodes, in the style of
/// the edge that reaches the node, then the other edges between two cards.
fn links(session: &FlowSession, shown: &Arranged, index: &AroundIndex<'_>) -> Vec<MapLink> {
    let link = |(from, to), tree, edge: Option<&FlowEdgeState>| MapLink {
        from,
        to,
        tree,
        label: edge.and_then(|e| e.label.clone()),
        style: edge.map_or(FlowStyle::Default, |e| e.style),
        dimmed: false,
    };
    let to_hub = shown.links.iter().map(|&(from, to)| {
        let edge = index.parent_edges[shown.cards[to].0];
        link((from, to), true, edge)
    });
    let mut node_to_card = vec![None; session.nodes.len()];
    for (card_idx, &(node, _)) in shown.cards.iter().enumerate() {
        node_to_card[node] = Some(card_idx);
    }
    let known: HashSet<(usize, usize)> = shown
        .links
        .iter()
        .map(|&(a, b)| (a.min(b), a.max(b)))
        .collect();
    let card = |id: &str| {
        let node = *index.id_to_index.get(id)?;
        node_to_card[node]
    };
    let others = session.edges.iter().filter_map(|edge| {
        let (from, to) = (card(&edge.from)?, card(&edge.to)?);
        let pair = (from.min(to), from.max(to));
        let new = from != to && !known.contains(&pair);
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

/// What `card` shows as a card. An open folder and its headings are only that
/// on the map that is the folder ([`super::open_folder`]).
fn card_state(card: Option<&FlowCardState>) -> FlowCardState {
    let mut card = card.cloned().unwrap_or_default();
    if matches!(card.border, FlowBorder::OpenFolder | FlowBorder::Heading) {
        card.border = FlowBorder::None;
    }
    card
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
        note: Vec::new(),
        body: Vec::new(),
        kind: MapBoxKind::Node(state.kind),
        x,
        y,
        width,
        height: card_rows(session, node),
        selected: false,
        dimmed: false,
        row_end: None,
        is_label: false,
        mark: None,
        style: FlowStyle::Default,
        card: Some(card_state(state.card.as_ref())),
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
        joints: Vec::new(),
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

#[cfg(test)]
#[path = "around_parity_tests.rs"]
mod parity_tests;
