//! Sanitization, bounds validation, incremental patching, and path matching.

use std::collections::BTreeSet;
use std::path::{Component, Path};

use super::card::{FlowColumnState, FlowLayout, validate_card, validate_line};
use super::error::FlowError;
use super::map_actions::validate_map_actions;
use super::session::FlowSession;
use super::told_paths::validate_paths;
use super::types::{
    FLOW_TITLE_PREFIX, FlowActionState, FlowEdgeState, FlowFilterState, FlowFilterUpdate,
    FlowGroupState, FlowNodeState, FlowTarget, FlowUpdateSpec, HOST_NODE_PREFIX, HOST_OWNER,
    MAX_ACTION_LABEL_CHARS, MAX_COUNT_LABEL_CHARS, MAX_EDGE_LABEL_CHARS, MAX_FILTER_LABEL_CHARS,
    MAX_FLOW_COLUMNS, MAX_FLOW_FILTERS, MAX_FLOW_FOLDERS, MAX_FLOW_TAGS, MAX_FLOW_TITLE_CHARS,
    MAX_GROUP_CHARS, MAX_NODE_BODY_CHARS, MAX_NODE_TITLE_CHARS, MAX_TAG_CHARS, limits, max_actions,
};

/// Formats the anti-spoofing flow title (`Plugin <plugin>: <title>`).
#[must_use]
pub fn format_flow_title(plugin: &str, title: &str) -> String {
    let clean_plugin = sanitize_single_line(plugin);
    let clean_title = sanitize_single_line(title);
    if plugin == HOST_OWNER {
        return clean_title;
    }
    if clean_title.is_empty() {
        format!("{FLOW_TITLE_PREFIX}{clean_plugin}")
    } else {
        format!("{FLOW_TITLE_PREFIX}{clean_plugin}: {clean_title}")
    }
}

pub(super) fn sanitize_single_line(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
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

/// Whether the lines of a review target, if any, can be looked up.
fn has_valid_lines(target: &FlowTarget) -> bool {
    match target {
        FlowTarget::Review {
            file,
            hunk,
            lines: Some(lines),
            ..
        } => file.is_some() && hunk.is_none() && lines.first <= lines.last,
        _ => true,
    }
}

fn validate_node(node: FlowNodeState, layout: FlowLayout) -> Result<FlowNodeState, FlowError> {
    let id = sanitize_single_line(&node.id);
    let reserved = id.starts_with(HOST_NODE_PREFIX);
    if id.is_empty() || reserved || id.chars().count() > MAX_NODE_TITLE_CHARS {
        return Err(FlowError::InvalidId(id));
    }
    if !has_valid_lines(&node.target) {
        return Err(FlowError::InvalidLines(id));
    }
    let title = sanitize_checked_single(&node.title, "node.title", MAX_NODE_TITLE_CHARS)?;
    let body = crate::chat::sanitize_text(&node.body);
    if body.chars().count() > MAX_NODE_BODY_CHARS {
        return Err(FlowError::TextTooLong {
            field: "node.body",
            max: MAX_NODE_BODY_CHARS,
        });
    }
    let max = max_actions(layout);
    if node.actions.len() > max {
        return Err(FlowError::TooManyActions(id, max));
    }
    let mut seen_actions = BTreeSet::new();
    let mut actions = Vec::with_capacity(node.actions.len());
    for action in node.actions {
        let action_id = sanitize_single_line(&action.id);
        if action_id.is_empty() || !seen_actions.insert(action_id.clone()) {
            return Err(FlowError::InvalidId(action_id));
        }
        let label = sanitize_checked_single(&action.label, "action.label", MAX_ACTION_LABEL_CHARS)?;
        let short = |text: Option<String>, field| {
            text.map(|text| sanitize_checked_single(&text, field, MAX_ACTION_LABEL_CHARS))
                .transpose()
        };
        let placeholder = short(action.placeholder, "action.placeholder")?;
        let section = short(action.section, "action.section")?;
        let key = action.key.filter(|c| !c.is_control());
        actions.push(FlowActionState {
            id: action_id,
            label,
            key,
            input: action.input,
            placeholder,
            section: section.filter(|s| !s.is_empty()),
        });
    }
    let group = match node.group {
        Some(g) => {
            let clean = sanitize_checked_single(&g, "node.group", MAX_GROUP_CHARS)?;
            (!clean.is_empty()).then_some(clean)
        }
        None => None,
    };
    let tags = validate_tags(node.tags, &id)?;
    Ok(FlowNodeState {
        id,
        title,
        body,
        kind: node.kind,
        target: node.target,
        actions,
        group,
        tags,
        card: node.card.map(validate_card).transpose()?,
    })
}

fn validate_tags(raw: Vec<String>, owner: &str) -> Result<Vec<String>, FlowError> {
    if raw.len() > MAX_FLOW_TAGS {
        return Err(FlowError::TooManyTags(owner.to_owned()));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for tag in raw {
        let clean = sanitize_checked_single(&tag, "tag", MAX_TAG_CHARS)?;
        if clean.is_empty() {
            return Err(FlowError::InvalidId(clean));
        }
        if seen.insert(clean.clone()) {
            out.push(clean);
        }
    }
    Ok(out)
}

pub(super) fn validate_filters(
    raw: Vec<FlowFilterState>,
) -> Result<Vec<FlowFilterState>, FlowError> {
    if raw.len() > MAX_FLOW_FILTERS {
        return Err(FlowError::TooManyFilters);
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for filter in raw {
        let id = sanitize_checked_single(&filter.id, "filter.id", MAX_TAG_CHARS)?;
        if id.is_empty() || !seen.insert(id.clone()) {
            return Err(FlowError::InvalidId(id));
        }
        let label = sanitize_checked_single(&filter.label, "filter.label", MAX_FILTER_LABEL_CHARS)?;
        let label = if label.is_empty() { id.clone() } else { label };
        out.push(FlowFilterState {
            id,
            label,
            style: filter.style,
        });
    }
    Ok(out)
}

/// Checks what group boxes count: at most one entry per label, as many as
/// a flow may have filters, each label and count label one short line.
pub(super) fn validate_groups(raw: Vec<FlowGroupState>) -> Result<Vec<FlowGroupState>, FlowError> {
    if raw.len() > MAX_FLOW_FILTERS {
        return Err(FlowError::TooManyFilters);
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for group in raw {
        let label = sanitize_checked_single(&group.label, "group.label", MAX_GROUP_CHARS)?;
        if label.is_empty() || !seen.insert(label.clone()) {
            return Err(FlowError::InvalidId(label));
        }
        let count_label = sanitize_checked_single(
            &group.count_label,
            "group.countLabel",
            MAX_COUNT_LABEL_CHARS,
        )?;
        out.push(FlowGroupState { label, count_label });
    }
    Ok(out)
}

/// Checks the columns of a board or timeline: each has a heading of its own.
pub(super) fn validate_columns(
    raw: Vec<FlowColumnState>,
) -> Result<Vec<FlowColumnState>, FlowError> {
    if raw.len() > MAX_FLOW_COLUMNS {
        return Err(FlowError::TooManyColumns);
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for column in raw {
        let label = sanitize_checked_single(&column.label, "column.label", MAX_GROUP_CHARS)?;
        if label.is_empty() || !seen.insert(label.clone()) {
            return Err(FlowError::InvalidId(label));
        }
        out.push(FlowColumnState { label, ..column });
    }
    Ok(out)
}

/// Checks the folders over a timeline: each once. One that is no node of the
/// flow doesn't show until it is.
pub(super) fn validate_folders(raw: &[String]) -> Result<Vec<String>, FlowError> {
    if raw.len() > MAX_FLOW_FOLDERS {
        return Err(FlowError::TooManyFolders);
    }
    let mut seen = BTreeSet::new();
    let ids = raw.iter().map(|id| sanitize_single_line(id));
    let checked = ids.map(|id| {
        if id.is_empty() || !seen.insert(id.clone()) {
            return Err(FlowError::InvalidId(id));
        }
        Ok(id)
    });
    checked.collect()
}

pub(super) fn validate_active_filter(
    raw: Option<String>,
    filters: &[FlowFilterState],
) -> Result<Option<String>, FlowError> {
    let Some(id) = raw else {
        return Ok(None);
    };
    let clean = sanitize_single_line(&id);
    if !filters.iter().any(|f| f.id == clean) {
        return Err(FlowError::UnknownFilter(clean));
    }
    Ok(Some(clean))
}

pub(super) fn validate_nodes(
    raw: Vec<FlowNodeState>,
    layout: FlowLayout,
) -> Result<Vec<FlowNodeState>, FlowError> {
    if raw.is_empty() {
        return Err(FlowError::EmptyNodes);
    }
    let (max, _) = limits(layout);
    if raw.len() > max {
        return Err(FlowError::TooManyNodes(max));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(raw.len());
    for node in raw {
        let clean = validate_node(node, layout)?;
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
    let tags = validate_tags(edge.tags, &format!("{from}->{to}"))?;
    Ok(FlowEdgeState {
        from,
        to,
        label,
        tags,
        style: edge.style,
    })
}

pub(super) fn validate_edges(
    raw: Vec<FlowEdgeState>,
    nodes: &[FlowNodeState],
    layout: FlowLayout,
) -> Result<Vec<FlowEdgeState>, FlowError> {
    let (_, max) = limits(layout);
    if raw.len() > max {
        return Err(FlowError::TooManyEdges(max));
    }
    raw.into_iter().map(|e| validate_edge(e, nodes)).collect()
}

/// Whether `node` is the plugin's, not one that Ruvi added.
fn is_sent(node: &FlowNodeState) -> bool {
    !node.id.starts_with(HOST_NODE_PREFIX)
}

pub(super) fn apply_update(
    session: &mut FlowSession,
    spec: FlowUpdateSpec,
) -> Result<(), FlowError> {
    let (max_nodes, max_edges) = limits(session.layout);
    if let Some(title) = spec.title {
        session.title = sanitize_checked_single(&title, "title", MAX_FLOW_TITLE_CHARS)?;
    }
    if let Some(paths) = spec.paths {
        session.told = validate_paths(paths)?;
    }
    if let Some(nodes) = spec.nodes {
        session.nodes = validate_nodes(nodes, session.layout)?;
        if spec.edges.is_none() {
            session.edges.retain(|e| {
                session.nodes.iter().any(|n| n.id == e.from)
                    && session.nodes.iter().any(|n| n.id == e.to)
            });
        }
    }
    if let Some(edges) = spec.edges {
        session.edges = validate_edges(edges, &session.nodes, session.layout)?;
    }
    for raw in spec.upsert_nodes {
        let node = validate_node(raw, session.layout)?;
        if let Some(existing) = session.nodes.iter_mut().find(|n| n.id == node.id) {
            *existing = node;
        } else {
            if session.nodes.iter().filter(|n| is_sent(n)).count() >= max_nodes {
                return Err(FlowError::TooManyNodes(max_nodes));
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
        // Ruvi's own nodes come and go with the plugin's.
        if !session.nodes.iter().any(is_sent) {
            return Err(FlowError::EmptyNodes);
        }
        session
            .edges
            .retain(|e| !removed.contains(&e.from) && !removed.contains(&e.to));
    }
    let removed: BTreeSet<(String, String)> = spec
        .remove_edges
        .iter()
        .map(|(from, to)| (sanitize_single_line(from), sanitize_single_line(to)))
        .collect();
    session
        .edges
        .retain(|e| !removed.contains(&(e.from.clone(), e.to.clone())));
    for raw in spec.upsert_edges {
        let edge = validate_edge(raw, &session.nodes)?;
        if let Some(existing) = session
            .edges
            .iter_mut()
            .find(|e| e.from == edge.from && e.to == edge.to)
        {
            *existing = edge;
        } else {
            if session.edges.len() >= max_edges {
                return Err(FlowError::TooManyEdges(max_edges));
            }
            session.edges.push(edge);
        }
    }
    if let Some(active) = spec.active {
        let clean = sanitize_single_line(&active);
        if !session.nodes.iter().any(|n| n.id == clean) {
            return Err(FlowError::UnknownNode(clean));
        }
        session.asked = Some(clean.clone());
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
    apply_filter_updates(session, spec.filters, spec.active_filter)?;
    if let Some(groups) = spec.groups {
        session.groups = validate_groups(groups)?;
    }
    apply_headings(session, spec.columns, spec.stages, spec.folders.as_deref())?;
    if let Some(folders) = spec.map_folders {
        session.map_folders = validate_folders(&folders)?;
    }
    if let Some(summary) = spec.summary {
        session.summary = validate_line(summary, "summary")?;
    }
    if let Some(actions) = spec.map_actions {
        session.map_actions = validate_map_actions(actions, session.layout)?;
    }
    Ok(())
}

/// Replaces the columns of the board, and the stages and folders of the
/// timeline.
fn apply_headings(
    session: &mut FlowSession,
    columns: Option<Vec<FlowColumnState>>,
    stages: Option<Vec<FlowColumnState>>,
    folders: Option<&[String]>,
) -> Result<(), FlowError> {
    if let Some(columns) = columns {
        session.columns = validate_columns(columns)?;
    }
    if let Some(stages) = stages {
        session.stages = validate_columns(stages)?;
    }
    if let Some(folders) = folders {
        session.folders = validate_folders(folders)?;
    }
    Ok(())
}

fn apply_filter_updates(
    session: &mut FlowSession,
    filters: Option<Vec<FlowFilterState>>,
    active_filter: FlowFilterUpdate,
) -> Result<(), FlowError> {
    if let Some(new_filters) = filters {
        session.filters = validate_filters(new_filters)?;
        if session
            .active_filter
            .as_deref()
            .is_some_and(|id| !session.filters.iter().any(|f| f.id == id))
        {
            session.active_filter = None;
        }
    }
    match active_filter {
        FlowFilterUpdate::Keep => {}
        FlowFilterUpdate::Clear => session.active_filter = None,
        FlowFilterUpdate::Set(id) => {
            session.active_filter = validate_active_filter(Some(id), &session.filters)?;
        }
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
