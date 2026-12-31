//! Box sizes, columns and rows: the tree from [`super::build`] turned into
//! a [`MapLayout`].

use std::collections::BTreeSet;

use super::super::session::FlowSession;
use super::build::{Item, Tree, build};
use super::tidy::{TidyTree, tidy_rows};
use super::wrap::{width, wrap};
use super::{
    GROUP_ID_PREFIX, GroupTone, MapBox, MapBoxKind, MapFolders, MapLayout, MapLink, MapSizes,
    MapView, MapZoom,
};
use crate::flow::card::FlowSpan;
use crate::flow::mark::{BoxMark, FlowMark};
use crate::flow::{FlowLayout, FlowNodeKind, FlowStyle, FlowTarget};

/// Cells a box takes beside its title: the left line, the cell of the
/// selection marker, and one space of padding on each side of the text.
const BOX_FRAME_CELLS: usize = 4;
/// Between a group's label and what it counts.
const COUNT_SEPARATOR: &str = " · ";
/// Empty columns between two columns of boxes, where the links run.
const COLUMN_GAP: usize = 6;
/// Empty rows between two neighbors in one column while only titles show.
const TITLE_ROW_GAP: usize = 0;
/// Empty rows between two neighbors in one column once boxes say more.
const CARD_ROW_GAP: usize = 1;
/// Empty columns between two columns of a minimap: room for a link's bend
/// and arrow.
const MINI_COLUMN_GAP: usize = 4;
/// The widest a title gets in a minimap, in cells; longer ones are cut.
const MINI_TITLE_CELLS: usize = 12;
/// The narrowest a growing box wraps its explanation, in cells: below it,
/// the map is wider than the view instead.
const MIN_GROWN_CELLS: usize = 32;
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
    let with_notes = view.zoom == MapZoom::Part;
    let mut boxes: Vec<MapBox> = (0..tree.items.len())
        .map(|item| make_box(session, &tree, item, with_notes, sizes))
        .collect();
    if density == Density::Mini {
        boxes.iter_mut().for_each(cut_title);
    }
    if let (true, Item::Node(node)) = (with_notes, &tree.items[selected]) {
        let cells = grown_cells(&tree.depth, &boxes, selected, sizes);
        grow(&mut boxes[selected], &session.nodes[*node].body, cells);
    }
    boxes[selected].selected = true;
    let heights: Vec<usize> = boxes.iter().map(|b| b.height).collect();
    let gap = if with_notes {
        CARD_ROW_GAP
    } else {
        TITLE_ROW_GAP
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
        columns: Vec::new(),
        folders: MapFolders::default(),
        list: false,
        shape: FlowLayout::Tree,
        line_detour: sizes.line_detour,
        can_enter_hub: false,
        block: None,
        detail: None,
        captions: Vec::new(),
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

/// How wide the explanation of box `selected` wraps: what the other columns
/// leave of the view, up to `textwidth`.
fn grown_cells(depths: &[usize], boxes: &[MapBox], selected: usize, sizes: MapSizes) -> usize {
    let column = depths[selected];
    let widths = column_widths(depths, boxes);
    let others: usize = widths
        .iter()
        .enumerate()
        .filter(|(depth, _)| *depth != column)
        .map(|(_, width)| width + COLUMN_GAP)
        .sum();
    let most = sizes.textwidth.saturating_sub(BOX_FRAME_CELLS).max(1);
    let left = sizes.view.0.saturating_sub(others + BOX_FRAME_CELLS);
    left.max(MIN_GROWN_CELLS).min(most)
}

/// Grows `b` to hold `text`, wrapped at `cells`.
fn grow(b: &mut MapBox, text: &str, cells: usize) {
    let lines = wrap(text, cells);
    let widest = lines.iter().map(|l| width(l)).max().unwrap_or(0);
    if !lines.is_empty() && b.has_note() {
        b.body.push(String::new());
    }
    b.body.extend(lines);
    b.height += b.body.len();
    b.width = b.width.max(widest + BOX_FRAME_CELLS);
}

/// The box of `item`, with its second line when `with_note`.
fn make_box(
    session: &FlowSession,
    tree: &Tree,
    item: usize,
    with_note: bool,
    sizes: MapSizes,
) -> MapBox {
    let (title, kind, note) = match &tree.items[item] {
        Item::Node(i) => {
            let node = &session.nodes[*i];
            let line = node.card.as_ref().and_then(|card| card.lines.first());
            let note = line.cloned().unwrap_or_default();
            (node.title.clone(), MapBoxKind::Node(node.kind), note)
        }
        Item::Group {
            label,
            members,
            collapsed,
        } => {
            let hidden = if *collapsed { members.len() } else { 0 };
            let (title, tone) = group_title(session, label, members);
            let note = group_note(session, label, members);
            (title, MapBoxKind::Group { hidden, tone }, note)
        }
    };
    let mark = mark_of(session, &tree.items[item]);
    let mark = mark.map(|mark| {
        if with_note {
            BoxMark::on_note(mark, note.is_empty())
        } else {
            BoxMark::after_title(mark)
        }
    });
    let mark_cells = mark.as_ref().map_or(0, BoxMark::cells);
    let note = if with_note {
        let most = sizes.textwidth.saturating_sub(BOX_FRAME_CELLS + mark_cells);
        cut_note(note, most.max(1))
    } else {
        Vec::new()
    };
    let mut title_cells = match kind {
        MapBoxKind::Group { hidden, .. } if hidden > 0 => {
            width(&title) + width(&hidden_label(hidden))
        }
        _ => width(&title),
    };
    let mut note_cells: usize = note.iter().map(|span| width(&span.text)).sum();
    if with_note {
        note_cells += mark_cells;
    } else {
        title_cells += mark_cells;
    }
    let style = match &tree.items[item] {
        Item::Node(i) => session.nodes[*i].card.as_ref().map(|card| card.style),
        Item::Group { .. } => None,
    };
    let mut made = MapBox {
        id: item_id(session, &tree.items[item]),
        title,
        height: 1,
        note,
        mark,
        style: style.unwrap_or_default(),
        body: Vec::new(),
        kind,
        x: 0,
        y: 0,
        width: title_cells.max(note_cells) + BOX_FRAME_CELLS,
        selected: false,
        dimmed: false,
        is_label: false,
        card: None,
    };
    made.height += usize::from(made.has_note());
    made
}

/// Ruvi's own mark on `item`. One that can run is never out of sight: a group
/// that hides it takes the mark.
fn mark_of(session: &FlowSession, item: &Item) -> Option<FlowMark> {
    let of = |i: &usize| session.marks.get(&session.nodes[*i].id).copied();
    match item {
        Item::Node(i) => of(i),
        Item::Group {
            members,
            collapsed: true,
            ..
        } => members
            .iter()
            .filter_map(of)
            .find(|m| *m == FlowMark::CanRun),
        Item::Group { .. } => None,
    }
}

/// What a group says under its title: how much it holds, unless its title
/// counts that already.
fn group_note(session: &FlowSession, label: &str, members: &[usize]) -> Vec<FlowSpan> {
    if session.groups.iter().any(|g| g.label == label) {
        return Vec::new();
    }
    let of_review = |i: &usize| matches!(session.nodes[*i].target, FlowTarget::Review { .. });
    let what = if members.iter().all(of_review) {
        "change"
    } else {
        "item"
    };
    let count = members.len();
    let s = if count == 1 { "" } else { "s" };
    vec![FlowSpan {
        text: format!("{count} {what}{s}"),
        style: FlowStyle::Muted,
        ..FlowSpan::default()
    }]
}

/// Cuts a second line to `most` cells.
fn cut_note(note: Vec<FlowSpan>, most: usize) -> Vec<FlowSpan> {
    let mut left = most;
    let mut kept = Vec::new();
    for mut span in note {
        if width(&span.text) > left {
            span.text = cut(&span.text, left);
            kept.push(span);
            break;
        }
        left -= width(&span.text);
        kept.push(span);
    }
    kept
}

/// `text` cut to `most` cells, with a mark at its end.
fn cut(text: &str, most: usize) -> String {
    let mut cut = String::new();
    for ch in text.chars() {
        if width(&cut) + width(&ch.to_string()) >= most {
            break;
        }
        cut.push(ch);
    }
    cut.push(CUT_MARK);
    cut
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
    let cut = cut(&b.title, MINI_TITLE_CELLS);
    let mark = b.mark.as_ref().filter(|mark| !mark.on_note);
    b.width = width(&cut) + mark.map_or(0, BoxMark::cells) + BOX_FRAME_CELLS;
    b.title = cut;
}

/// What a collapsed group box adds after its title: how many nodes it
/// holds.
#[must_use]
pub fn hidden_label(hidden: usize) -> String {
    format!(" +{hidden}")
}

/// The width of each depth's column: that of its widest box.
fn column_widths(depths: &[usize], boxes: &[MapBox]) -> Vec<usize> {
    let columns = depths.iter().copied().max().map_or(0, |d| d + 1);
    let mut widths = vec![0; columns];
    for (item, b) in boxes.iter().enumerate() {
        widths[depths[item]] = widths[depths[item]].max(b.width);
    }
    widths
}

/// The left column of each depth.
fn column_lefts(depths: &[usize], boxes: &[MapBox], gap: usize) -> Vec<usize> {
    let widths = column_widths(depths, boxes);
    let mut lefts = Vec::with_capacity(widths.len());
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
