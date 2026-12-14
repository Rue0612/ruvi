//! Sanitization, bounds validation, incremental patching, and path matching.

use std::collections::BTreeSet;
use std::path::{Component, Path};

use super::session::FlowSession;
use super::types::{
    FLOW_TITLE_PREFIX, FlowActionState, FlowEdgeState, FlowError, FlowNodeState, FlowUpdateSpec,
    MAX_ACTION_LABEL_CHARS, MAX_EDGE_LABEL_CHARS, MAX_FLOW_ACTIONS, MAX_FLOW_EDGES, MAX_FLOW_NODES,
    MAX_FLOW_TITLE_CHARS, MAX_NODE_BODY_CHARS, MAX_NODE_TITLE_CHARS,
};

/// Formats the anti-spoofing flow title (`Plugin <plugin>: <title>`).
#[must_use]
pub fn format_flow_title(plugin: &str, title: &str) -> String {
    let clean_plugin = sanitize_single_line(plugin);
    let clean_title = sanitize_single_line(title);
    if clean_title.is_empty() {
        format!("{FLOW_TITLE_PREFIX}{clean_plugin}")
    } else {
        format!("{FLOW_TITLE_PREFIX}{clean_plugin}: {clean_title}")
    }
}

pub(super) fn sanitize_single_line(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn sanitize_multiline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\t' => out.push(' '),
            '\n' => out.push('\n'),
            other if other.is_control() => {}
            other => out.push(other),
        }
    }
    out
}

pub(super) fn sanitize_checked_single(
    raw: &str,
    field: &'static str,
    max: usize,
) -> Result<String, FlowError> {
    let clean = sanitize_single_line(raw);
    if clean.chars().count() > max {
        return Err(FlowError::TextTooLong { field, max });
    }
    Ok(clean)
}

fn validate_node(node: FlowNodeState) -> Result<FlowNodeState, FlowError> {
    let id = sanitize_single_line(&node.id);
    if id.is_empty() || id.chars().count() > MAX_NODE_TITLE_CHARS {
        return Err(FlowError::InvalidId(id));
    }
    let title = sanitize_checked_single(&node.title, "node.title", MAX_NODE_TITLE_CHARS)?;
    let body = sanitize_multiline(&node.body);
    if body.chars().count() > MAX_NODE_BODY_CHARS {
        return Err(FlowError::TextTooLong {
            field: "node.body",
            max: MAX_NODE_BODY_CHARS,
        });
    }
    if node.actions.len() > MAX_FLOW_ACTIONS {
        return Err(FlowError::TooManyActions(id));
    }
    let mut seen_actions = BTreeSet::new();
    let mut actions = Vec::with_capacity(node.actions.len());
    for action in node.actions {
        let action_id = sanitize_single_line(&action.id);
        if action_id.is_empty() || !seen_actions.insert(action_id.clone()) {
            return Err(FlowError::InvalidId(action_id));
        }
        let label = sanitize_checked_single(&action.label, "action.label", MAX_ACTION_LABEL_CHARS)?;
        let placeholder = match action.placeholder {
            Some(p) => Some(sanitize_checked_single(
                &p,
                "action.placeholder",
                MAX_ACTION_LABEL_CHARS,
            )?),
            None => None,
        };
        let key = action.key.filter(|c| !c.is_control());
        actions.push(FlowActionState {
            id: action_id,
            label,
            key,
            input: action.input,
            placeholder,
        });
    }
    Ok(FlowNodeState {
        id,
        title,
        body,
        kind: node.kind,
        target: node.target,
        actions,
    })
}

pub(super) fn validate_nodes(raw: Vec<FlowNodeState>) -> Result<Vec<FlowNodeState>, FlowError> {
    if raw.is_empty() {
        return Err(FlowError::EmptyNodes);
    }
    if raw.len() > MAX_FLOW_NODES {
        return Err(FlowError::TooManyNodes);
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for node in raw {
        let clean = validate_node(node)?;
        if !seen.insert(clean.id.clone()) {
            return Err(FlowError::InvalidId(clean.id));
        }
        out.push(clean);
    }
    Ok(out)
}

fn validate_edge(edge: FlowEdgeState, nodes: &[FlowNodeState]) -> Result<FlowEdgeState, FlowError> {
    let from = sanitize_single_line(&edge.from);
    let to = sanitize_single_line(&edge.to);
    if !nodes.iter().any(|n| n.id == from) {
        return Err(FlowError::UnknownNode(from));
    }
    if !nodes.iter().any(|n| n.id == to) {
        return Err(FlowError::UnknownNode(to));
    }
    let label = match edge.label {
        Some(l) => {
            let clean = sanitize_checked_single(&l, "edge.label", MAX_EDGE_LABEL_CHARS)?;
            (!clean.is_empty()).then_some(clean)
        }
        None => None,
    };
    Ok(FlowEdgeState { from, to, label })
}

pub(super) fn validate_edges(
    raw: Vec<FlowEdgeState>,
    nodes: &[FlowNodeState],
) -> Result<Vec<FlowEdgeState>, FlowError> {
    if raw.len() > MAX_FLOW_EDGES {
        return Err(FlowError::TooManyEdges);
    }
    raw.into_iter().map(|e| validate_edge(e, nodes)).collect()
}

pub(super) fn apply_update(
    session: &mut FlowSession,
    spec: FlowUpdateSpec,
) -> Result<(), FlowError> {
    if let Some(title) = spec.title {
        session.title = sanitize_checked_single(&title, "title", MAX_FLOW_TITLE_CHARS)?;
    }
    if let Some(nodes) = spec.nodes {
        session.nodes = validate_nodes(nodes)?;
        if spec.edges.is_none() {
            session.edges.retain(|e| {
                session.nodes.iter().any(|n| n.id == e.from)
                    && session.nodes.iter().any(|n| n.id == e.to)
            });
        }
    }
    if let Some(edges) = spec.edges {
        session.edges = validate_edges(edges, &session.nodes)?;
    }
    for raw in spec.upsert_nodes {
        let node = validate_node(raw)?;
        if let Some(existing) = session.nodes.iter_mut().find(|n| n.id == node.id) {
            *existing = node;
        } else {
            if session.nodes.len() >= MAX_FLOW_NODES {
                return Err(FlowError::TooManyNodes);
            }
            session.nodes.push(node);
        }
    }
    if !spec.remove_nodes.is_empty() {
        let removed: BTreeSet<String> = spec
            .remove_nodes
            .into_iter()
            .map(|id| sanitize_single_line(&id))
            .collect();
        session.nodes.retain(|n| !removed.contains(&n.id));
        if session.nodes.is_empty() {
            return Err(FlowError::EmptyNodes);
        }
        session
            .edges
            .retain(|e| !removed.contains(&e.from) && !removed.contains(&e.to));
    }
    for raw in spec.upsert_edges {
        let edge = validate_edge(raw, &session.nodes)?;
        if let Some(existing) = session
            .edges
            .iter_mut()
            .find(|e| e.from == edge.from && e.to == edge.to)
        {
            *existing = edge;
        } else {
            if session.edges.len() >= MAX_FLOW_EDGES {
                return Err(FlowError::TooManyEdges);
            }
            session.edges.push(edge);
        }
    }
    if let Some(active) = spec.active {
        let clean = sanitize_single_line(&active);
        if !session.nodes.iter().any(|n| n.id == clean) {
            return Err(FlowError::UnknownNode(clean));
        }
        if session.active_node != clean {
            session.active_node = clean;
            session.input = None;
        }
    } else if !session.nodes.iter().any(|n| n.id == session.active_node) {
        session.active_node = session.nodes[0].id.clone();
        session.input = None;
    }
    if let Some(mode) = spec.mode {
        session.mode = mode;
    }
    Ok(())
}

fn normalize_components(path: &Path) -> Vec<Component<'_>> {
    path.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .collect()
}

/// Component-boundary-safe path comparison supporting relative anchor vs absolute buffer path.
pub(super) fn paths_match(anchor: &Path, query: &Path) -> bool {
    let a = normalize_components(anchor);
    let q = normalize_components(query);
    if a.is_empty() || q.is_empty() {
        return false;
    }
    if a == q {
        return true;
    }
    match (anchor.is_absolute(), query.is_absolute()) {
        (false, true) => q.ends_with(&a),
        (true, false) => a.ends_with(&q),
        _ => false,
    }
}
