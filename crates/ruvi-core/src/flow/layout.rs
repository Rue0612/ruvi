//! Deterministic layered topological layout for the bird's-eye flowchart map.

use std::collections::{BTreeMap, VecDeque};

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

/// Computes a deterministic layered box layout for `nodes` and `edges`.
pub(super) fn compute_map_layout(
    nodes: &[FlowNodeState],
    edges: &[FlowEdgeState],
    active_node: &str,
) -> FlowMapLayout {
    if nodes.is_empty() {
        return FlowMapLayout::default();
    }
    let n = nodes.len();
    let id_to_idx: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect();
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
    let layers = assign_layers(n, &adj, &mut in_deg);
    let mut by_layer: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (idx, &layer) in layers.iter().enumerate() {
        by_layer.entry(layer).or_default().push(idx);
    }
    let mut boxes = Vec::with_capacity(n);
    let mut node_to_box = vec![0usize; n];
    let mut max_width = 0usize;
    let mut max_height = 0usize;
    for (layer_idx, (_, indices)) in by_layer.into_iter().enumerate() {
        let y = layer_idx * (MAP_BOX_HEIGHT + MAP_ROW_GAP);
        let mut x = 0usize;
        for idx in indices {
            let node = &nodes[idx];
            let width = (UnicodeWidthStr::width(node.title.as_str()) + MAP_BOX_PADDING)
                .clamp(MAP_BOX_MIN_WIDTH, MAP_BOX_MAX_WIDTH);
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
            });
            x += width + MAP_COL_GAP;
            max_width = max_width.max(x.saturating_sub(MAP_COL_GAP));
        }
        max_height = max_height.max(y + MAP_BOX_HEIGHT);
    }
    let edge_lines = edges
        .iter()
        .filter_map(|edge| {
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
            })
        })
        .collect();
    FlowMapLayout {
        width: max_width,
        height: max_height,
        boxes,
        edges: edge_lines,
    }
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
