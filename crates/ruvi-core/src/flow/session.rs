//! State and navigation for a single open [`FlowSession`].

use std::path::Path;

use super::card::{FlowColumnState, FlowLayout, FlowSpan};
use super::map_actions::FlowMapActionState;
use super::types::{
    CodeAnchor, FlowActionEvent, FlowBranch, FlowEdgeState, FlowFilterState, FlowGroupState,
    FlowInputState, FlowNodeState, FlowSnapshot, FlowTarget, FlowViewMode, MAX_INPUT_CHARS,
};
use super::validate::{format_flow_title, paths_match};

/// State of a single open flow overlay.
#[derive(Clone, Debug, Eq)]
pub struct FlowSession {
    /// Unique session identifier.
    pub id: u64,
    /// Owning plugin name.
    pub plugin: String,
    /// Sanitized flow title.
    pub title: String,
    /// Nodes in declaration order.
    pub nodes: Vec<FlowNodeState>,
    /// Directed edges connecting nodes.
    pub edges: Vec<FlowEdgeState>,
    /// Currently active node id.
    pub active_node: String,
    /// The node the plugin asked to go to, until its map does.
    pub asked: Option<String>,
    /// Current display mode (`Step` or `Map`).
    pub mode: FlowViewMode,
    /// Active inline reply prompt, if open.
    pub input: Option<FlowInputState>,
    /// Optional layer filter pills shown in `Map` mode.
    pub filters: Vec<FlowFilterState>,
    /// Currently selected layer filter id (`None` = show all).
    pub active_filter: Option<String>,
    /// What group boxes count in `Map` mode.
    pub groups: Vec<FlowGroupState>,
    /// How the map places the nodes.
    pub layout: FlowLayout,
    /// The columns of the board, from left to right.
    pub columns: Vec<FlowColumnState>,
    /// The line over an [`FlowLayout::Around`] map.
    pub summary: Vec<FlowSpan>,
    /// Going out of the outer map of an [`FlowLayout::Around`] flow closes it.
    pub back: bool,
    /// What can be done with the whole map.
    pub map_actions: Vec<FlowMapActionState>,
    /// Monotonic revision incremented on every state mutation.
    pub(crate) revision: u64,
}

impl PartialEq for FlowSession {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.plugin == other.plugin
            && self.title == other.title
            && self.nodes == other.nodes
            && self.edges == other.edges
            && self.active_node == other.active_node
            && self.asked == other.asked
            && self.mode == other.mode
            && self.input == other.input
            && self.filters == other.filters
            && self.active_filter == other.active_filter
            && self.groups == other.groups
            && self.layout == other.layout
            && self.columns == other.columns
            && self.summary == other.summary
            && self.back == other.back
            && self.map_actions == other.map_actions
    }
}

impl FlowSession {
    /// Monotonic revision incremented on every state mutation.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) const fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
    /// Anti-spoofing display title: always prefixed with `Plugin <name>`.
    #[must_use]
    pub fn display_title(&self) -> String {
        format_flow_title(&self.plugin, &self.title)
    }

    /// Returns the currently active node.
    #[must_use]
    pub fn active(&self) -> Option<&FlowNodeState> {
        self.nodes.iter().find(|n| n.id == self.active_node)
    }

    /// Returns the anchor target of the currently active node.
    #[must_use]
    pub fn active_target(&self) -> &FlowTarget {
        self.active().map_or(&FlowTarget::None, |n| &n.target)
    }

    /// Outgoing edges originating at `node_id`.
    #[must_use]
    pub fn outgoing_edges(&self, node_id: &str) -> Vec<&FlowEdgeState> {
        self.edges.iter().filter(|e| e.from == node_id).collect()
    }

    /// Advances to the next node in the order the flow lists them, so that
    /// no node is skipped. Links are followed with [`Self::follow_branch`].
    pub fn next_step(&mut self) -> bool {
        let next_id = self
            .node_index(&self.active_node)
            .and_then(|i| self.nodes.get(i + 1))
            .map(|n| n.id.clone());
        next_id.is_some_and(|id| self.switch_active(id))
    }

    /// Steps back to the previous node in the order the flow lists them.
    pub fn prev_step(&mut self) -> bool {
        let prev_id = self
            .node_index(&self.active_node)
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| self.nodes.get(i))
            .map(|n| n.id.clone());
        prev_id.is_some_and(|id| self.switch_active(id))
    }

    /// Follows the `idx`-th outgoing branch from the active node.
    pub fn follow_branch(&mut self, idx: usize) -> bool {
        let target = self
            .edges
            .iter()
            .filter(|e| e.from == self.active_node)
            .nth(idx)
            .map(|e| e.to.clone());
        target.is_some_and(|id| self.switch_active(id))
    }

    /// Selects a node by id. Returns `true` if the node exists.
    pub fn select_node(&mut self, id: &str) -> bool {
        if self.node_index(id).is_none() {
            return false;
        }
        if self.active_node != id {
            id.clone_into(&mut self.active_node);
            self.input = None;
            self.bump_revision();
        }
        true
    }

    /// Toggles between `Step` and `Map` display modes.
    pub fn toggle_mode(&mut self) -> FlowViewMode {
        self.mode = match self.mode {
            FlowViewMode::Step => FlowViewMode::Map,
            FlowViewMode::Map => FlowViewMode::Step,
        };
        self.bump_revision();
        self.mode
    }

    /// Cycles to the next layer filter pill (`All -> f0 -> f1 -> ... -> All`).
    pub fn cycle_filter_next(&mut self) -> bool {
        if self.filters.is_empty() {
            return false;
        }
        self.active_filter = match self.active_filter.as_deref() {
            None => Some(self.filters[0].id.clone()),
            Some(cur) => {
                let idx = self.filters.iter().position(|f| f.id == cur);
                idx.and_then(|i| self.filters.get(i + 1))
                    .map(|f| f.id.clone())
            }
        };
        self.bump_revision();
        true
    }

    /// Cycles to the previous layer filter pill (`All -> last -> ... -> f0 -> All`).
    pub fn cycle_filter_prev(&mut self) -> bool {
        if self.filters.is_empty() {
            return false;
        }
        self.active_filter = match self.active_filter.as_deref() {
            None => self.filters.last().map(|f| f.id.clone()),
            Some(cur) => {
                let idx = self.filters.iter().position(|f| f.id == cur);
                idx.and_then(|i| i.checked_sub(1))
                    .and_then(|i| self.filters.get(i))
                    .map(|f| f.id.clone())
            }
        };
        self.bump_revision();
        true
    }

    /// Selects a specific layer filter (`None` resets to `All`).
    pub fn set_filter(&mut self, filter_id: Option<&str>) -> bool {
        let changed = match filter_id {
            None => {
                let changed = self.active_filter.is_some();
                self.active_filter = None;
                changed
            }
            Some(id) => {
                if !self.filters.iter().any(|f| f.id == id) {
                    return false;
                }
                let changed = self.active_filter.as_deref() != Some(id);
                self.active_filter = Some(id.to_owned());
                changed
            }
        };
        if changed {
            self.bump_revision();
        }
        changed
    }

    /// Triggers an action by id on the active node.
    ///
    /// Actions with `input == true` open the inline reply prompt and return `None`.
    /// Actions with `input == false` emit a [`FlowActionEvent`] immediately.
    pub fn trigger_action(&mut self, action_id: &str) -> Option<FlowActionEvent> {
        let action = self
            .active()?
            .actions
            .iter()
            .find(|a| a.id == action_id)?
            .clone();
        if action.input {
            self.input = Some(FlowInputState {
                action_id: action.id,
                placeholder: action.placeholder.unwrap_or_default(),
                buffer: String::new(),
                cursor: 0,
            });
            self.bump_revision();
            return None;
        }
        Some(FlowActionEvent {
            flow: self.id,
            plugin: self.plugin.clone(),
            node: self.active_node.clone(),
            action: action.id,
            text: None,
        })
    }

    /// Triggers an action on the active node matching shortcut `ch`.
    pub fn trigger_action_key(&mut self, ch: char) -> Option<FlowActionEvent> {
        let node = self.active()?;
        let action_id = node
            .actions
            .iter()
            .find(|a| a.key == Some(ch))
            .or_else(|| {
                node.actions
                    .iter()
                    .find(|a| a.key.is_some_and(|k| k.eq_ignore_ascii_case(&ch)))
            })
            .map(|a| a.id.clone())?;
        self.trigger_action(&action_id)
    }

    /// Inserts a printable character at the inline input cursor.
    pub fn input_insert_char(&mut self, ch: char) -> bool {
        let Some(input) = self.input.as_mut() else {
            return false;
        };
        if ch.is_control() || input.buffer.chars().count() >= MAX_INPUT_CHARS {
            return false;
        }
        let byte_idx = char_to_byte_idx(&input.buffer, input.cursor);
        input.buffer.insert(byte_idx, ch);
        input.cursor += 1;
        self.bump_revision();
        true
    }

    /// Deletes the character before the inline input cursor.
    pub fn input_backspace(&mut self) -> bool {
        let Some(input) = self.input.as_mut() else {
            return false;
        };
        if input.cursor == 0 {
            return false;
        }
        let end = char_to_byte_idx(&input.buffer, input.cursor);
        let start = char_to_byte_idx(&input.buffer, input.cursor - 1);
        input.buffer.replace_range(start..end, "");
        input.cursor -= 1;
        self.bump_revision();
        true
    }

    /// Moves the inline input cursor one character left.
    pub fn input_move_left(&mut self) -> bool {
        let Some(input) = self.input.as_mut() else {
            return false;
        };
        if input.cursor == 0 {
            return false;
        }
        input.cursor -= 1;
        self.bump_revision();
        true
    }

    /// Moves the inline input cursor one character right.
    pub fn input_move_right(&mut self) -> bool {
        let Some(input) = self.input.as_mut() else {
            return false;
        };
        if input.cursor >= input.buffer.chars().count() {
            return false;
        }
        input.cursor += 1;
        self.bump_revision();
        true
    }

    /// Submits the inline reply, closing only the input box while keeping the flow open.
    pub fn input_submit(&mut self) -> Option<FlowActionEvent> {
        let input = self.input.take()?;
        self.bump_revision();
        Some(FlowActionEvent {
            flow: self.id,
            plugin: self.plugin.clone(),
            node: self.active_node.clone(),
            action: input.action_id,
            text: Some(input.buffer),
        })
    }

    /// Cancels the inline reply prompt without closing the flow.
    pub fn input_cancel(&mut self) -> bool {
        let cancelled = self.input.take().is_some();
        if cancelled {
            self.bump_revision();
        }
        cancelled
    }

    /// Returns all buffer code anchors belonging to `path`.
    #[must_use]
    pub fn anchors_for_buffer(&self, path: &Path) -> Vec<CodeAnchor> {
        self.nodes
            .iter()
            .filter_map(|node| match &node.target {
                FlowTarget::Buffer {
                    path: target,
                    line,
                    end_line,
                } if paths_match(target, path) => {
                    let start = line.unwrap_or(0);
                    let end = end_line.unwrap_or(start).max(start);
                    Some(CodeAnchor {
                        flow_id: self.id,
                        node_id: node.id.clone(),
                        start_line: start,
                        end_line: end,
                        kind: node.kind,
                        active: node.id == self.active_node,
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// Finds the best matching node anchored at `(path, line)` (0-based line).
    #[must_use]
    pub fn node_at_buffer_line(&self, path: &Path, line: usize) -> Option<&str> {
        let mut fallback: Option<&str> = None;
        for node in &self.nodes {
            if let FlowTarget::Buffer {
                path: target,
                line: start,
                end_line,
            } = &node.target
                && paths_match(target, path)
            {
                match start {
                    Some(s) => {
                        let end = end_line.unwrap_or(*s).max(*s);
                        if line >= *s && line <= end {
                            return Some(node.id.as_str());
                        }
                    }
                    None if fallback.is_none() => fallback = Some(node.id.as_str()),
                    None => {}
                }
            }
        }
        fallback
    }

    /// Finds the best matching node anchored to a review file/hunk.
    #[must_use]
    pub fn node_at_review_hunk(
        &self,
        review_id: u64,
        file: &Path,
        hunk: Option<usize>,
    ) -> Option<&str> {
        let mut best: Option<(u8, &str)> = None;
        for node in &self.nodes {
            let FlowTarget::Review {
                review,
                file: target_file,
                hunk: target_hunk,
                ..
            } = &node.target
            else {
                continue;
            };
            if *review != review_id {
                continue;
            }
            if !target_file.as_ref().is_none_or(|f| paths_match(f, file)) {
                continue;
            }
            let score = match (target_file.is_some(), *target_hunk, hunk) {
                (true, Some(th), Some(qh)) if th == qh => 4,
                (true, None, _) => 3,
                (false, Some(th), Some(qh)) if th == qh => 2,
                (false, None, _) => 1,
                _ => continue,
            };
            if best.is_none_or(|(b, _)| score > b) {
                best = Some((score, node.id.as_str()));
            }
        }
        best.map(|(_, id)| id)
    }

    /// Builds a complete frontend-agnostic [`FlowSnapshot`] for rendering.
    #[must_use]
    pub fn snapshot(&self) -> FlowSnapshot {
        let active_index = self.node_index(&self.active_node).unwrap_or(0);
        let active_node = self.nodes[active_index].clone();
        let branches = self
            .outgoing_edges(&active_node.id)
            .into_iter()
            .map(|edge| {
                let label = edge.label.clone().unwrap_or_else(|| {
                    self.nodes
                        .iter()
                        .find(|n| n.id == edge.to)
                        .map_or_else(|| edge.to.clone(), |n| n.title.clone())
                });
                FlowBranch {
                    to: edge.to.clone(),
                    label,
                }
            })
            .collect();
        FlowSnapshot {
            id: self.id,
            plugin: self.plugin.clone(),
            title: self.title.clone(),
            mode: self.mode,
            active_node,
            active_index,
            total_nodes: self.nodes.len(),
            branches,
            has_prev: active_index > 0,
            has_next: active_index + 1 < self.nodes.len(),
            input: self.input.clone(),
            filters: self.filters.clone(),
            active_filter: self.active_filter.clone(),
        }
    }

    pub(super) fn node_index(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    fn switch_active(&mut self, id: String) -> bool {
        if self.active_node == id || self.node_index(&id).is_none() {
            return false;
        }
        self.active_node = id;
        self.input = None;
        self.bump_revision();
        true
    }
}

fn char_to_byte_idx(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(idx, _)| idx)
}
