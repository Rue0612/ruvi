//! Box sizes, columns and rows: the tree from [`super::build`] turned into
//! a [`MapLayout`].

use std::collections::BTreeSet;

use super::super::session::FlowSession;
use super::build::{Item, Tree, build};
use super::tidy::{TidyTree, tidy_rows};
use super::wrap::{width, wrap};
use super::{
    GROUP_ID_PREFIX, GroupTone, MapBox, MapBoxKind, MapLayout, MapLink, MapSizes, MapView, MapZoom,
};
use crate::flow::{FlowLayout, FlowNodeKind, FlowStyle};

/// Cells a box takes beside its title: the left line, the cell of the
/// selection marker, and one space of padding on each side of the text.
const BOX_FRAME_CELLS: usize = 4;
/// Between a group's label and what it counts.
const COUNT_SEPARATOR: &str = " · ";
/// Empty columns between two columns of boxes, where the links run.
const COLUMN_GAP: usize = 6;
/// Empty rows between two neighbors in one column while only titles show.
const TITLE_ROW_GAP: usize = 0;
/// Empty rows between two neighbors in one column once boxes grew.
const GROWN_ROW_GAP: usize = 1;
/// Empty columns between two columns of a minimap: room for a link's bend
/// and arrow.
const MINI_COLUMN_GAP: usize = 4;
/// The widest a title gets in a minimap, in cells; longer ones are cut.
const MINI_TITLE_CELLS: usize = 12;
/// What ends a title a minimap cuts.
const CUT_MARK: char = '…';

/// How tightly a map is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Density {
    /// The map tab's own map.
    Full,
    /// A minimap: titles cut short and columns close together.
    Mini,
}

/// Lays the map of `session` out as `view` shows it.
#[must_use]
pub(super) fn layout(
    session: &FlowSession,
    view: &MapView,
    sizes: MapSizes,
    density: Density,
) -> MapLayout {
    // A group no node carries any more (the plugin changed the flow) shows
    // the whole map again.
    let level = view
        .level
        .as_deref()
        .filter(|l| session.nodes.iter().any(|n| n.group.as_deref() == Some(*l)));
    let collapse = view.zoom == MapZoom::Groups && level.is_none();
    let tree = build(&session.nodes, &session.edges, collapse, level);
    if tree.items.is_empty() {
        return MapLayout::default();
    }
    let selected = selected_item(session, view, &tree);
    let grown = grown_items(&tree, view.zoom, selected);
    let mut boxes: Vec<MapBox> = (0..tree.items.len())
        .map(|item| make_box(session, &tree, item, grown.contains(&item), sizes))
        .collect();
    if density == Density::Mini {
        boxes.iter_mut().for_each(cut_title);
    }
    boxes[selected].selected = true;
    let heights: Vec<usize> = boxes.iter().map(|b| b.height).collect();
    let gap = if grown.is_empty() {
        TITLE_ROW_GAP
    } else {
        GROWN_ROW_GAP
    };
    let rows = tidy_rows(
        TidyTree {
            children: &tree.children,
            root: 0,
            heights: &heights,
            gap,
        },
        &tree.depth,
    );
    let gap = match density {
        Density::Full => COLUMN_GAP,
        Density::Mini => MINI_COLUMN_GAP,
    };
    let columns = column_lefts(&tree.depth, &boxes, gap);
    for (item, b) in boxes.iter_mut().enumerate() {
        b.x = columns[tree.depth[item]];
        b.y = rows[item];
    }
    dim_by_filter(session, &tree, &mut boxes);
    let links = links(session, &tree, &boxes);
    MapLayout {
        from_afar: false,
        behind: Vec::new(),
        trail: Vec::new(),
        middle: None,
        width: boxes.iter().map(|b| b.x + b.width).max().unwrap_or(0),
        height: boxes.iter().map(|b| b.y + b.height).max().unwrap_or(0),
        boxes,
        links,
        level: level.map(str::to_owned),
        shape: FlowLayout::Tree,
        line_detour: sizes.line_detour,
        can_enter_hub: false,
    }
}

/// The id of the box that stands for `item`.
pub(super) fn item_id(session: &FlowSession, item: &Item) -> String {
    match item {
        Item::Node(i) => session.nodes[*i].id.clone(),
        Item::Group { label, .. } => format!("{GROUP_ID_PREFIX}{label}"),
    }
}

/// The item of the selected box: the one the view names, else the item
/// showing the flow's active node, else the root.
fn selected_item(session: &FlowSession, view: &MapView, tree: &Tree) -> usize {
    let named = view.selected.as_deref().and_then(|id| {
        tree.items
            .iter()
            .position(|item| item_id(session, item) == id)
            .or_else(|| {
                session
                    .nodes
                    .iter()
                    .position(|n| n.id == id)
                    .map(|i| tree.node_item[i])
            })
    });
    named
        .or_else(|| {
            session
                .nodes
                .iter()
                .position(|n| n.id == session.active_node)
                .map(|i| tree.node_item[i])
        })
        .unwrap_or(0)
}

/// The items that grow at `zoom`: in [`MapZoom::Part`], the selected one,
/// its parent and its children.
fn grown_items(tree: &Tree, zoom: MapZoom, selected: usize) -> BTreeSet<usize> {
    if zoom != MapZoom::Part {
        return BTreeSet::new();
    }
    let mut grown: BTreeSet<usize> = tree.children[selected].iter().copied().collect();
    grown.insert(selected);
    grown.extend(tree.parent[selected]);
    grown
}

fn make_box(
    session: &FlowSession,
    tree: &Tree,
    item: usize,
    grown: bool,
    sizes: MapSizes,
) -> MapBox {
    let (title, kind, text) = match &tree.items[item] {
        Item::Node(i) => {
            let node = &session.nodes[*i];
            (
                node.title.clone(),
                MapBoxKind::Node(node.kind),
                node.body.as_str(),
            )
        }
        Item::Group {
            label,
            members,
            collapsed,
        } => {
            let hidden = if *collapsed { members.len() } else { 0 };
            let (title, tone) = group_title(session, label, members);
            (title, MapBoxKind::Group { hidden, tone }, "")
        }
    };
    let text_cells = sizes.textwidth.saturating_sub(BOX_FRAME_CELLS).max(1);
    let body = if grown {
        wrap(text, text_cells)
    } else {
        Vec::new()
    };
    let title_cells = match kind {
        MapBoxKind::Group { hidden, .. } if hidden > 0 => {
            width(&title) + width(&hidden_label(hidden))
        }
        _ => width(&title),
    };
    let widest = body
        .iter()
        .map(|l| width(l))
        .chain([title_cells])
        .max()
        .unwrap_or(0);
    MapBox {
        id: item_id(session, &tree.items[item]),
        title,
        height: 1 + body.len(),
        body,
        kind,
        x: 0,
        y: 0,
        width: widest + BOX_FRAME_CELLS,
        selected: false,
        dimmed: false,
        card: None,
    }
}

/// A group box's title and color, both from its nodes: with a count label
/// from the plugin, `Label · passed/total count label`, where `passed`
/// counts the nodes that are not a risk.
fn group_title(session: &FlowSession, label: &str, members: &[usize]) -> (String, GroupTone) {
    let risks = members
        .iter()
        .filter(|&&i| session.nodes[i].kind == FlowNodeKind::Risk)
        .count();
    let counted = session.groups.iter().find(|g| g.label == label);
    let tone = match (risks, counted) {
        (0, None) => GroupTone::Plain,
        (0, Some(_)) => GroupTone::Ok,
        _ => GroupTone::Risk,
    };
    let title = match counted {
        Some(group) => format!(
            "{label}{COUNT_SEPARATOR}{}/{} {}",
            members.len() - risks,
            members.len(),
            group.count_label
        ),
        None => label.to_owned(),
    };
    (title, tone)
}

/// Cuts a box's title to [`MINI_TITLE_CELLS`] for a minimap.
fn cut_title(b: &mut MapBox) {
    if width(&b.title) <= MINI_TITLE_CELLS {
        return;
    }
    let mut cut = String::new();
    for ch in b.title.chars() {
        if width(&cut) + width(&ch.to_string()) >= MINI_TITLE_CELLS {
            break;
        }
        cut.push(ch);
    }
    cut.push(CUT_MARK);
    b.width = width(&cut) + BOX_FRAME_CELLS;
    b.title = cut;
}

/// What a collapsed group box adds after its title: how many nodes it
/// holds.
#[must_use]
pub fn hidden_label(hidden: usize) -> String {
    format!(" +{hidden}")
}

/// The left column of each depth: each column is as wide as its widest
/// box.
fn column_lefts(depths: &[usize], boxes: &[MapBox], gap: usize) -> Vec<usize> {
    let columns = depths.iter().copied().max().map_or(0, |d| d + 1);
    let mut widths = vec![0; columns];
    for (item, b) in boxes.iter().enumerate() {
        widths[depths[item]] = widths[depths[item]].max(b.width);
    }
    let mut lefts = Vec::with_capacity(columns);
    let mut x = 0;
    for w in widths {
        lefts.push(x);
        x += w + gap;
    }
    lefts
}

/// Dims what the active layer filter leaves out: nodes without its tag
/// that no edge with the tag touches, and groups all of whose nodes are
/// dimmed (decision 0018).
fn dim_by_filter(session: &FlowSession, tree: &Tree, boxes: &mut [MapBox]) {
    let Some(tag) = session.active_filter.as_deref() else {
        return;
    };
    let mut touched = BTreeSet::new();
    for edge in session
        .edges
        .iter()
        .filter(|e| e.tags.iter().any(|t| t == tag))
    {
        touched.insert(edge.from.as_str());
        touched.insert(edge.to.as_str());
    }
    let node_dimmed = |i: usize| {
        let node = &session.nodes[i];
        !node.tags.iter().any(|t| t == tag) && !touched.contains(node.id.as_str())
    };
    for (item, b) in boxes.iter_mut().enumerate() {
        b.dimmed = match &tree.items[item] {
            Item::Node(i) => node_dimmed(*i),
            Item::Group { members, .. } => members.iter().all(|&i| node_dimmed(i)),
        };
    }
}

/// The tree's links, then the flow's edges that are not tree links, each
/// between the boxes that show their ends, once.
fn links(session: &FlowSession, tree: &Tree, boxes: &[MapBox]) -> Vec<MapLink> {
    let mut links = Vec::new();
    let mut seen = BTreeSet::new();
    for (item, parent) in tree.parent.iter().enumerate() {
        if let Some(parent) = *parent {
            seen.insert((parent, item));
            links.push(MapLink {
                from: parent,
                to: item,
                tree: true,
                label: None,
                style: FlowStyle::Default,
                dimmed: boxes[item].dimmed,
            });
        }
    }
    let node_index = |id: &str| session.nodes.iter().position(|n| n.id == id);
    let tag = session.active_filter.as_deref();
    for edge in &session.edges {
        let (Some(from), Some(to)) = (node_index(&edge.from), node_index(&edge.to)) else {
            continue;
        };
        let (from, to) = (tree.node_item[from], tree.node_item[to]);
        if from == to || seen.contains(&(from, to)) || seen.contains(&(to, from)) {
            continue;
        }
        seen.insert((from, to));
        links.push(MapLink {
            from,
            to,
            tree: false,
            label: edge.label.clone(),
            style: edge.style,
            dimmed: tag.is_some_and(|t| !edge.tags.iter().any(|e| e == t)),
        });
    }
    links
}
