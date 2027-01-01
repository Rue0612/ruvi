//! Frontend-agnostic composable `ui/flow` overlay engine (AGENTS.md rule 10).
//!
//! Unifies linear walkthroughs, bird's-eye branching flowcharts, clickable code
//! anchors ("code as button"), and inline real-time replies without coupling to
//! any terminal or protocol crate.

mod card;
mod error;
mod host_nodes;
mod input;
pub mod map;
mod map_actions;
mod mark;
mod menu;
mod paths;
mod session;
#[cfg(test)]
mod test_parts;
mod told_paths;
mod types;
mod typing;
mod validate;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub use self::card::{
    FlowBorder, FlowCardState, FlowColumnState, FlowDetail, FlowLayout, FlowPlace, FlowProgress,
    FlowSpan, MAX_CARD_AFTER, MAX_CARD_LABEL_CHARS, MAX_CARD_LINES, MAX_LINE_SPANS,
    MAX_MAP_NAME_CHARS, MAX_PLACE, MAX_SPAN_CHARS, MAX_VIEW_NAME_CHARS,
};
pub use self::error::FlowError;
pub use self::map_actions::FlowMapActionState;
pub use self::mark::{BoxMark, FlowMark, MarkPlace};
pub use self::menu::{CardMenu, CardMenuLine, CardMenuRow};
pub use self::paths::{FlowJoint, FlowPath, FlowPaths, FlowStep, JointMark};
pub use self::session::FlowSession;
pub use self::told_paths::{FlowLook, MAX_PATHS, MAX_STEPS, ToldPath, ToldStep};
pub use self::types::{
    CodeAnchor, FLOW_TITLE_PREFIX, FlowActionEvent, FlowActionState, FlowBranch, FlowEdgeState,
    FlowFilterState, FlowFilterUpdate, FlowGroupState, FlowInputState, FlowLines, FlowNodeKind,
    FlowNodeState, FlowOpenSpec, FlowReviewLayout, FlowSnapshot, FlowStyle, FlowTarget,
    FlowUpdateSpec, FlowViewMode, HOST_NODE_PREFIX, HOST_OWNER, MAX_ACTION_LABEL_CHARS,
    MAX_CARD_ACTIONS, MAX_CARD_EDGES, MAX_CARD_NODES, MAX_COUNT_LABEL_CHARS, MAX_EDGE_LABEL_CHARS,
    MAX_FILTER_LABEL_CHARS, MAX_FLOW_ACTIONS, MAX_FLOW_COLUMNS, MAX_FLOW_EDGES, MAX_FLOW_FILTERS,
    MAX_FLOW_FOLDERS, MAX_FLOW_NODES, MAX_FLOW_TAGS, MAX_FLOW_TITLE_CHARS, MAX_FLOWS_PER_PLUGIN,
    MAX_GROUP_CHARS, MAX_INPUT_CHARS, MAX_NODE_BODY_CHARS, MAX_NODE_TITLE_CHARS, MAX_TAG_CHARS,
};
pub use self::validate::format_flow_title;

use self::card::validate_line;
use self::map_actions::validate_map_actions;
use self::validate::{
    apply_update, sanitize_checked_single, sanitize_single_line, validate_active_filter,
    validate_columns, validate_edges, validate_filters, validate_folders, validate_groups,
    validate_nodes,
};

pub use self::typing::CardTyping;

/// Whether `session` shows step cards. A map of cards and one of Ruvi's own
/// live only in their tabs.
fn has_steps(session: &FlowSession) -> bool {
    session.layout == FlowLayout::Tree && session.plugin != HOST_OWNER
}

/// Store managing zero or more open plugin [`FlowSession`]s (topmost is active).
#[derive(Clone, Debug, Default)]
pub struct FlowStore {
    sessions: Vec<FlowSession>,
    next_id: u64,
}

impl FlowStore {
    /// Creates an empty store.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sessions: Vec::new(),
            next_id: 1,
        }
    }

    /// Opens a validated flow session on top of the stack and returns its id.
    pub fn open(&mut self, plugin: &str, spec: FlowOpenSpec) -> Result<u64, FlowError> {
        let plugin = sanitize_single_line(plugin);
        if plugin.is_empty() {
            return Err(FlowError::EmptyPlugin);
        }
        if self.sessions.iter().filter(|s| s.plugin == plugin).count() >= MAX_FLOWS_PER_PLUGIN {
            return Err(FlowError::TooManyFlows);
        }
        let title = sanitize_checked_single(
            spec.title.as_deref().unwrap_or(""),
            "title",
            MAX_FLOW_TITLE_CHARS,
        )?;
        let nodes = validate_nodes(spec.nodes, spec.layout)?;
        let edges = validate_edges(spec.edges, &nodes, spec.layout)?;
        let filters = validate_filters(spec.filters)?;
        let active_filter = validate_active_filter(spec.active_filter, &filters)?;
        let groups = validate_groups(spec.groups)?;
        let columns = validate_columns(spec.columns)?;
        let stages = validate_columns(spec.stages)?;
        let folders = validate_folders(&spec.folders)?;
        let map_folders = validate_folders(&spec.map_folders)?;
        let map_name = spec.map_name.unwrap_or_default();
        let map_name = sanitize_checked_single(&map_name, "mapName", MAX_VIEW_NAME_CHARS)?;
        let summary = validate_line(spec.summary, "summary")?;
        let active_node = match spec.active {
            Some(id) => {
                let id = sanitize_single_line(&id);
                if !nodes.iter().any(|n| n.id == id) {
                    return Err(FlowError::UnknownNode(id));
                }
                id
            }
            None => nodes[0].id.clone(),
        };
        let map_actions = validate_map_actions(spec.map_actions, spec.layout)?;
        let told = told_paths::validate_paths(spec.paths)?;
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        self.sessions.push(FlowSession {
            id,
            plugin,
            title,
            nodes,
            edges,
            active_node,
            asked: None,
            mode: match spec.layout {
                FlowLayout::Tree => spec.mode,
                _ => FlowViewMode::Map,
            },
            input: None,
            filters,
            active_filter,
            groups,
            paths: None,
            told,
            look: FlowLook::Unset,
            layout: spec.layout,
            columns,
            stages,
            folders,
            map_folders,
            map_name,
            summary,
            revision: 1,
            back: spec.back,
            map_actions,
            marks: BTreeMap::new(),
        });
        Ok(id)
    }

    /// Updates an existing flow (full replace and/or incremental patch) atomically.
    pub fn update(
        &mut self,
        plugin: &str,
        flow_id: u64,
        spec: FlowUpdateSpec,
    ) -> Result<(), FlowError> {
        let idx = self.index_of(plugin, flow_id)?;
        let mut candidate = self.sessions[idx].clone();
        apply_update(&mut candidate, spec)?;
        candidate.bump_revision();
        self.sessions[idx] = candidate;
        Ok(())
    }

    /// Focuses an open flow (moving it to top), optionally jumping to a node or mode.
    pub fn focus(
        &mut self,
        plugin: &str,
        flow_id: u64,
        node: Option<&str>,
        mode: Option<FlowViewMode>,
    ) -> Result<(), FlowError> {
        let idx = self.index_of(plugin, flow_id)?;
        if let Some(node_id) = node {
            let clean = sanitize_single_line(node_id);
            if self.sessions[idx].node_index(&clean).is_none() {
                return Err(FlowError::UnknownNode(clean));
            }
            self.sessions[idx].asked = Some(clean.clone());
            if self.sessions[idx].active_node != clean {
                self.sessions[idx].active_node = clean;
                self.sessions[idx].input = None;
            }
        }
        if let Some(m) = mode {
            self.sessions[idx].mode = m;
        }
        self.sessions[idx].bump_revision();
        let session = self.sessions.remove(idx);
        self.sessions.push(session);
        Ok(())
    }

    /// Closes a flow owned by `plugin`.
    pub fn close(&mut self, plugin: &str, flow_id: u64) -> Result<(), FlowError> {
        let idx = self.index_of(plugin, flow_id)?;
        self.sessions.remove(idx);
        Ok(())
    }

    /// Closes the active flow, returning `(plugin, flow_id)`.
    pub fn close_active(&mut self) -> Option<(String, u64)> {
        let at = self.sessions.iter().rposition(has_steps)?;
        let session = self.sessions.remove(at);
        Some((session.plugin, session.id))
    }

    /// Drops all flows owned by `plugin` (e.g. on plugin crash or shutdown).
    pub fn drop_plugin(&mut self, plugin: &str) -> usize {
        let before = self.sessions.len();
        self.sessions.retain(|s| s.plugin != plugin);
        before - self.sessions.len()
    }

    /// Returns the active flow session: the topmost one with step cards.
    #[must_use]
    pub fn active(&self) -> Option<&FlowSession> {
        self.sessions.iter().rfind(|s| has_steps(s))
    }

    /// Returns a mutable reference to the active flow session.
    pub fn active_mut(&mut self) -> Option<&mut FlowSession> {
        self.sessions.iter_mut().rfind(|s| has_steps(s))
    }

    /// Looks up a flow session by id.
    #[must_use]
    pub fn get(&self, flow_id: u64) -> Option<&FlowSession> {
        self.sessions.iter().find(|s| s.id == flow_id)
    }

    /// Looks up a flow session by id, to change it.
    pub fn get_mut(&mut self, flow_id: u64) -> Option<&mut FlowSession> {
        self.sessions.iter_mut().find(|s| s.id == flow_id)
    }

    /// Every open flow, the topmost one last.
    #[must_use]
    pub fn sessions(&self) -> &[FlowSession] {
        &self.sessions
    }

    /// Builds a render snapshot of the active flow, if any.
    #[must_use]
    pub fn active_snapshot(&self) -> Option<FlowSnapshot> {
        self.active().map(FlowSession::snapshot)
    }

    /// Whether no flows are open.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    /// Number of open flows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    /// Unique plugin names that currently own at least one open flow.
    #[must_use]
    pub fn owners(&self) -> BTreeSet<&str> {
        self.sessions.iter().map(|s| s.plugin.as_str()).collect()
    }

    /// Returns all buffer code anchors for `path` (topmost/active flow first).
    #[must_use]
    pub fn anchors_for_buffer(&self, path: &Path) -> Vec<CodeAnchor> {
        self.sessions
            .iter()
            .rev()
            .flat_map(|s| s.anchors_for_buffer(path))
            .collect()
    }

    /// Finds `(flow_id, node_id)` anchored at `(path, line)`, preferring the active flow.
    #[must_use]
    pub fn find_at_buffer_line(&self, path: &Path, line: usize) -> Option<(u64, &str)> {
        self.sessions
            .iter()
            .rev()
            .find_map(|s| s.node_at_buffer_line(path, line).map(|n| (s.id, n)))
    }

    /// Finds the node id anchored at `(path, line)` in the active or topmost matching flow.
    #[must_use]
    pub fn node_at_buffer_line(&self, path: &Path, line: usize) -> Option<&str> {
        self.find_at_buffer_line(path, line).map(|(_, id)| id)
    }

    /// Finds `(flow_id, node_id)` anchored to a review file/hunk, preferring the active flow.
    #[must_use]
    pub fn find_at_review_hunk(
        &self,
        review_id: u64,
        file: &Path,
        hunk: Option<usize>,
    ) -> Option<(u64, &str)> {
        self.sessions.iter().rev().find_map(|s| {
            s.node_at_review_hunk(review_id, file, hunk)
                .map(|n| (s.id, n))
        })
    }

    /// Finds the node id anchored to a review file/hunk.
    #[must_use]
    pub fn node_at_review_hunk(
        &self,
        review_id: u64,
        file: &Path,
        hunk: Option<usize>,
    ) -> Option<&str> {
        self.find_at_review_hunk(review_id, file, hunk)
            .map(|(_, id)| id)
    }

    /// Activates the flow and node matching `(flow_id, node_id)` (brings flow to top).
    pub fn activate_node(&mut self, flow_id: u64, node_id: &str) -> bool {
        let Some(idx) = self.sessions.iter().position(|s| s.id == flow_id) else {
            return false;
        };
        if !self.sessions[idx].select_node(node_id) {
            return false;
        }
        let session = self.sessions.remove(idx);
        self.sessions.push(session);
        true
    }

    fn index_of(&self, plugin: &str, flow_id: u64) -> Result<usize, FlowError> {
        self.sessions
            .iter()
            .position(|s| s.id == flow_id && s.plugin == plugin)
            .ok_or(FlowError::NotFound(flow_id))
    }
}

#[cfg(test)]
#[path = "../flow_tests.rs"]
mod tests;

#[cfg(test)]
mod anchor_tests;

#[cfg(test)]
mod step_tests;

#[cfg(test)]
mod layers_tests;
