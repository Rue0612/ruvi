//! Deterministic layered topological layout for the bird's-eye flowchart map.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use unicode_width::UnicodeWidthStr;

use super::types::{FlowEdgeState, FlowMapEdgeLine, FlowMapLayout, FlowMapNodeBox, FlowNodeState};

/// Minimum width (in display cells) of a box in the bird's-eye map layout.
const MAP_BOX_MIN_WIDTH: usize = 14;
/// Maximum width (in display cells) of a box in the bird's-eye map layout.
const MAP_BOX_MAX_WIDTH: usize = 24;
/// Height (in display rows) of every node box: top border, title, bottom border.
const MAP_BOX_HEIGHT: usize = 3;
/// Horizontal gap between sibling boxes in the same map layer.
const MAP_COL_GAP: usize = 4;
/// Vertical gap between consecutive map layers (for arrows and edge labels).
const MAP_ROW_GAP: usize = 2;
/// Horizontal frame around a box title: left/right border + 1 space padding each.
const MAP_BOX_PADDING: usize = 4;

/// Computes a deterministic layered box layout for `nodes` and `edges`,
/// applying layer-filter dimming when `active_filter` is set or direct
/// focus-neighborhood dimming around `active_node` otherwise.
pub(super) fn compute_map_layout(
    nodes: &[FlowNodeState],
    edges: &[FlowEdgeState],
    active_node: &str,
    active_filter: Option<&str>,
) -> FlowMapLayout {
    if nodes.is_empty() {
        return FlowMapLayout::default();
    }
    let id_to_idx: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect();
    let layers = compute_layers(nodes.len(), edges, &id_to_idx);
    let (dimmed_nodes, highlighted_edges, dimmed_edges) =
        compute_emphasis(nodes, edges, active_node, active_filter);
    let (boxes, node_to_box, width, height) =
        place_boxes(nodes, &layers, active_node, &dimmed_nodes);
    let edge_lines = edges
        .iter()
        .enumerate()
        .filter_map(|(edge_idx, edge)| {
            let &u = id_to_idx.get(edge.from.as_str())?;
            let &v = id_to_idx.get(edge.to.as_str())?;
            Some(FlowMapEdgeLine {
                from: edge.from.clone(),
                to: edge.to.clone(),
                label: edge.label.clone(),
                from_box: node_to_box[u],
                to_box: node_to_box[v],
                from_layer: layers[u],
                to_layer: layers[v],
                style: edge.style,
                highlighted: highlighted_edges[edge_idx],
                dimmed: dimmed_edges[edge_idx],
            })
        })
        .collect();
    FlowMapLayout {
        width,
        height,
        boxes,
        edges: edge_lines,
    }
}

fn compute_layers(
    n: usize,
    edges: &[FlowEdgeState],
    id_to_idx: &BTreeMap<&str, usize>,
) -> Vec<usize> {
    let mut adj = vec![Vec::new(); n];
    let mut in_deg = vec![0usize; n];
    for edge in edges {
        if let (Some(&u), Some(&v)) = (
            id_to_idx.get(edge.from.as_str()),
            id_to_idx.get(edge.to.as_str()),
        ) && u != v
        {
            adj[u].push(v);
            in_deg[v] += 1;
        }
    }
    assign_layers(n, &adj, &mut in_deg)
}

fn place_boxes(
    nodes: &[FlowNodeState],
    layers: &[usize],
    active_node: &str,
    dimmed_nodes: &[bool],
) -> (Vec<FlowMapNodeBox>, Vec<usize>, usize, usize) {
    let mut by_layer: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (idx, &layer) in layers.iter().enumerate() {
        by_layer.entry(layer).or_default().push(idx);
    }
    let mut boxes = Vec::with_capacity(nodes.len());
    let mut node_to_box = vec![0usize; nodes.len()];
    let mut max_width = 0usize;
    let mut max_height = 0usize;
    for (layer_idx, (_, mut indices)) in by_layer.into_iter().enumerate() {
        // Keep siblings in the same visual group adjacent while preserving order.
        indices.sort_by_key(|&idx| nodes[idx].group.as_deref());
        let y = layer_idx * (MAP_BOX_HEIGHT + MAP_ROW_GAP);
        let mut x = 0usize;
        for idx in indices {
            let node = &nodes[idx];
            let label_w = UnicodeWidthStr::width(node.title.as_str())
                .max(node.group.as_deref().map_or(0, UnicodeWidthStr::width));
            let width = (label_w + MAP_BOX_PADDING).clamp(MAP_BOX_MIN_WIDTH, MAP_BOX_MAX_WIDTH);
            node_to_box[idx] = boxes.len();
            boxes.push(FlowMapNodeBox {
                id: node.id.clone(),
                title: node.title.clone(),
                kind: node.kind,
                x,
                y,
                width,
                height: MAP_BOX_HEIGHT,
                selected: node.id == active_node,
                group: node.group.clone(),
                dimmed: dimmed_nodes[idx],
            });
            x += width + MAP_COL_GAP;
            max_width = max_width.max(x.saturating_sub(MAP_COL_GAP));
        }
        max_height = max_height.max(y + MAP_BOX_HEIGHT);
    }
    (boxes, node_to_box, max_width, max_height)
}

fn compute_emphasis(
    nodes: &[FlowNodeState],
    edges: &[FlowEdgeState],
    active_node: &str,
    active_filter: Option<&str>,
) -> (Vec<bool>, Vec<bool>, Vec<bool>) {
    if let Some(tag) = active_filter {
        let mut highlighted_edges = vec![false; edges.len()];
        let mut active_endpoints = BTreeSet::new();
        for (idx, edge) in edges.iter().enumerate() {
            if edge.tags.iter().any(|t| t == tag) {
                highlighted_edges[idx] = true;
                active_endpoints.insert(edge.from.as_str());
                active_endpoints.insert(edge.to.as_str());
            }
        }
        let dimmed_nodes = nodes
            .iter()
            .map(|n| !n.tags.iter().any(|t| t == tag) && !active_endpoints.contains(n.id.as_str()))
            .collect();
        let dimmed_edges = highlighted_edges.iter().map(|&h| !h).collect();
        return (dimmed_nodes, highlighted_edges, dimmed_edges);
    }

    if edges.is_empty() {
        return (vec![false; nodes.len()], Vec::new(), Vec::new());
    }
    let mut neighborhood = BTreeSet::new();
    neighborhood.insert(active_node);
    let mut highlighted_edges = vec![false; edges.len()];
    for (idx, edge) in edges.iter().enumerate() {
        if edge.from == active_node || edge.to == active_node {
            highlighted_edges[idx] = true;
            neighborhood.insert(edge.from.as_str());
            neighborhood.insert(edge.to.as_str());
        }
    }
    let any_outside = nodes.iter().any(|n| !neighborhood.contains(n.id.as_str()));
    let dimmed_nodes = nodes
        .iter()
        .map(|n| any_outside && !neighborhood.contains(n.id.as_str()))
        .collect();
    let dimmed_edges = highlighted_edges.iter().map(|&h| !h).collect();
    (dimmed_nodes, highlighted_edges, dimmed_edges)
}

fn assign_layers(n: usize, adj: &[Vec<usize>], in_deg: &mut [usize]) -> Vec<usize> {
    let mut layer = vec![0usize; n];
    let mut visited = vec![false; n];
    let mut queue = VecDeque::new();
    for i in 0..n {
        if in_deg[i] == 0 {
            queue.push_back(i);
            visited[i] = true;
        }
    }
    let max_layer = n.saturating_sub(1);
    while let Some(u) = queue.pop_front() {
        for &v in &adj[u] {
            layer[v] = layer[v].max((layer[u] + 1).min(max_layer));
            in_deg[v] = in_deg[v].saturating_sub(1);
            if in_deg[v] == 0 && !visited[v] {
                visited[v] = true;
                queue.push_back(v);
            }
        }
    }
    // Cycle fallback: place any remaining cyclic components deterministically.
    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.push_back(start);
        while let Some(u) = queue.pop_front() {
            for &v in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    layer[v] = layer[v].max((layer[u] + 1).min(max_layer));
                    queue.push_back(v);
                }
            }
        }
    }
    layer
}
