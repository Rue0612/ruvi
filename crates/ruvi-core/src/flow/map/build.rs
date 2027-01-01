//! The tree the map draws: the flow's first node as the root, one item per
//! `group` label under it holding that group's nodes, and every other node
//! under the source of its first incoming edge (or the root). Inside a
//! group (a nested map), the group is the root and only its nodes go in.
//!
//! Only the flow's own nodes and edges go in, so a map can come from any
//! flow, whatever made it.

use std::collections::BTreeMap;

use super::super::types::{FlowEdgeState, FlowNodeState};

/// One item of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Item {
    /// A node of the flow, by index.
    Node(usize),
    /// A group Ruvi draws for a `group` label, with its nodes in order.
    Group {
        /// The group's label.
        label: String,
        /// Indices of the group's nodes.
        members: Vec<usize>,
        /// Whether the members are hidden inside the group's box.
        collapsed: bool,
    },
}

/// The tree, ready to place.
#[derive(Clone, Debug, Default)]
pub(super) struct Tree {
    /// Every item; item 0 is the root.
    pub(super) items: Vec<Item>,
    /// Children of each item, in the flow's node order.
    pub(super) children: Vec<Vec<usize>>,
    /// Parent of each item; the root has none.
    pub(super) parent: Vec<Option<usize>>,
    /// Depth of each item: the column it is drawn in.
    pub(super) depth: Vec<usize>,
    /// The item that shows each node: its own, or its collapsed group.
    pub(super) node_item: Vec<usize>,
}

/// Builds the tree of `nodes` and `edges`; with `collapse_groups`, each
/// group's nodes are hidden inside the group's item. With `level`, the
/// tree inside that group.
pub(super) fn build(
    nodes: &[FlowNodeState],
    edges: &[FlowEdgeState],
    collapse_groups: bool,
    level: Option<&str>,
) -> Tree {
    if nodes.is_empty() {
        return Tree::default();
    }
    if let Some(label) = level {
        return build_level(nodes, edges, label);
    }
    let mut tree = Tree {
        items: vec![Item::Node(0)],
        node_item: vec![0; nodes.len()],
        ..Tree::default()
    };
    let group_item = add_items(&mut tree, nodes, collapse_groups);
    let sources = sources(nodes, edges);
    tree.parent = vec![None; tree.items.len()];
    tree.children = vec![Vec::new(); tree.items.len()];
    let mut placed = vec![false; tree.items.len()];
    placed[0] = true;
    for (i, node) in nodes.iter().enumerate().skip(1) {
        let group = node
            .group
            .as_deref()
            .and_then(|g| group_item.get(g).copied());
        if let Some(g) = group
            && !placed[g]
        {
            tree.parent[g] = Some(0);
            tree.children[0].push(g);
            placed[g] = true;
        }
        let item = tree.node_item[i];
        if placed[item] {
            continue;
        }
        let parent = group.unwrap_or_else(|| edge_parent(&tree, &sources[i], item));
        tree.parent[item] = Some(parent);
        tree.children[parent].push(item);
        placed[item] = true;
    }
    tree.depth = depths(&tree.children);
    tree
}

/// The tree inside group `label`: the group as the root, each of its nodes
/// under the node its first incoming edge comes from (or the root). Nodes
/// outside the group are shown by the root.
fn build_level(nodes: &[FlowNodeState], edges: &[FlowEdgeState], label: &str) -> Tree {
    let members: Vec<usize> = (1..nodes.len())
        .filter(|&i| nodes[i].group.as_deref() == Some(label))
        .collect();
    let mut tree = Tree {
        items: vec![Item::Group {
            label: label.to_owned(),
            members: members.clone(),
            collapsed: false,
        }],
        node_item: vec![0; nodes.len()],
        ..Tree::default()
    };
    for &i in &members {
        tree.items.push(Item::Node(i));
        tree.node_item[i] = tree.items.len() - 1;
    }
    let sources = sources(nodes, edges);
    tree.parent = vec![None; tree.items.len()];
    tree.children = vec![Vec::new(); tree.items.len()];
    for &i in &members {
        let item = tree.node_item[i];
        let parent = edge_parent(&tree, &sources[i], item);
        tree.parent[item] = Some(parent);
        tree.children[parent].push(item);
    }
    tree.depth = depths(&tree.children);
    tree
}

/// Adds one item per group label (in the order the labels first appear)
/// and one per node that shows on its own. Returns each label's item.
fn add_items<'a>(
    tree: &mut Tree,
    nodes: &'a [FlowNodeState],
    collapse_groups: bool,
) -> BTreeMap<&'a str, usize> {
    let mut group_item: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, node) in nodes.iter().enumerate().skip(1) {
        if let Some(label) = node.group.as_deref() {
            let g = *group_item.entry(label).or_insert_with(|| {
                tree.items.push(Item::Group {
                    label: label.to_owned(),
                    members: Vec::new(),
                    collapsed: collapse_groups,
                });
                tree.items.len() - 1
            });
            if let Item::Group { members, .. } = &mut tree.items[g] {
                members.push(i);
            }
            if collapse_groups {
                tree.node_item[i] = g;
                continue;
            }
        }
        tree.items.push(Item::Node(i));
        tree.node_item[i] = tree.items.len() - 1;
    }
    group_item
}

/// The nodes with an edge to each node, in the order of the edges.
fn sources(nodes: &[FlowNodeState], edges: &[FlowEdgeState]) -> Vec<Vec<usize>> {
    let ids = nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i));
    let index: BTreeMap<&str, usize> = ids.collect();
    let mut sources = vec![Vec::new(); nodes.len()];
    for edge in edges {
        let ends = (index.get(edge.from.as_str()), index.get(edge.to.as_str()));
        if let (Some(&from), Some(&to)) = ends {
            sources[to].push(from);
        }
    }
    sources
}

/// The item a node without a group hangs from: the one showing the first of
/// its `sources`, unless that would close a loop, else the root.
fn edge_parent(tree: &Tree, sources: &[usize], item: usize) -> usize {
    sources
        .iter()
        .map(|&from| tree.node_item[from])
        .find(|&candidate| candidate != item && !is_ancestor(tree, item, candidate))
        .unwrap_or(0)
}

/// Whether `item` is `of` or one of the parents above it so far.
fn is_ancestor(tree: &Tree, item: usize, of: usize) -> bool {
    let mut at = Some(of);
    let mut steps = 0;
    while let Some(v) = at {
        if v == item {
            return true;
        }
        steps += 1;
        if steps > tree.items.len() {
            return true;
        }
        at = tree.parent[v];
    }
    false
}

fn depths(children: &[Vec<usize>]) -> Vec<usize> {
    let mut depth = vec![0; children.len()];
    let mut stack = vec![0];
    while let Some(v) = stack.pop() {
        for &w in &children[v] {
            depth[w] = depth[v] + 1;
            stack.push(w);
        }
    }
    depth
}
