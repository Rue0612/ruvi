//! Host wiring for composable external-plugin `ui/flow` overlays.
//!
//! Bridges `ruvi_protocols::plugin` RPC payloads (`ui/flow/open`, `ui/flow/update`,
//! `ui/flow/focus`, `ui/flow/close`) to [`ruvi_core::flow::FlowStore`], renders via
//! [`ruvi_tui::ui::flow::render_flow`], and produces structured [`FlowJumpTarget`]
//! updates and [`FlowOutgoing`] notifications (`ui/flow/action`, `ui/flow/closed`).

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "wired into dispatch and event loop in Wave 3")
)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ruvi_core::flow::{
    CodeAnchor, FlowActionEvent, FlowActionState, FlowEdgeState, FlowError, FlowNodeKind,
    FlowNodeState, FlowOpenSpec, FlowReviewLayout, FlowSnapshot, FlowStore, FlowTarget,
    FlowUpdateSpec, FlowViewMode,
};
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    FlowAction as ProtoFlowAction, FlowEdge as ProtoFlowEdge, FlowId, FlowNode as ProtoFlowNode,
    FlowNodeKind as ProtoFlowNodeKind, FlowTarget as ProtoFlowTarget,
    FlowViewMode as ProtoFlowViewMode, ReviewId, ReviewLayout, UiFlowActionParams,
    UiFlowCloseParams, UiFlowClosedParams, UiFlowFocusParams, UiFlowOpenParams, UiFlowOpenResult,
    UiFlowUpdateParams, ViewId,
};
use ruvi_tui::ui::flow::{hit_test_flow_map, render_flow};
use ruvi_tui::ui::{CellGrid, UiTheme};

/// Editor navigation target requested when a flow activates or switches nodes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlowJumpTarget {
    /// Open or jump to a buffer line / line range.
    Buffer {
        /// Target file path.
        path: PathBuf,
        /// 0-based start line.
        line: Option<usize>,
        /// 0-based inclusive end line.
        end_line: Option<usize>,
    },
    /// Focus a review session, file, hunk, and optional diff layout.
    Review {
        /// Review session id.
        review: ReviewId,
        /// Optional file path inside the review.
        file: Option<PathBuf>,
        /// Optional 0-based hunk index.
        hunk: Option<usize>,
        /// Optional diff layout switch (`side_by_side` / `inline`).
        layout: Option<ReviewLayout>,
    },
    /// Jump to a line inside an open plugin view.
    View {
        /// Target plugin view id.
        view: ViewId,
        /// Optional 0-based line inside the view.
        line: Option<usize>,
    },
}

/// Outgoing JSON-RPC notification queued for an external plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlowOutgoing {
    /// `ui/flow/action` notification.
    Action {
        /// Owning plugin name.
        plugin: String,
        /// Typed notification payload.
        params: UiFlowActionParams,
    },
    /// `ui/flow/closed` notification.
    Closed {
        /// Owning plugin name.
        plugin: String,
        /// Typed notification payload.
        params: UiFlowClosedParams,
    },
}

/// Result of feeding a [`KeyPress`] to [`PluginFlows::handle_key`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowKeyOutcome {
    /// Whether the flow overlay handled the key.
    pub consumed: bool,
    /// Optional editor navigation target when the active node changed.
    pub jump: Option<FlowJumpTarget>,
    /// Whether the overlay visual state changed and needs a redraw.
    pub redraw: bool,
}

impl FlowKeyOutcome {
    const fn handled(jump: Option<FlowJumpTarget>, redraw: bool) -> Self {
        Self {
            consumed: true,
            jump,
            redraw,
        }
    }
}

/// Host manager for all open external-plugin `ui/flow` overlays.
#[derive(Clone, Debug, Default)]
pub struct PluginFlows {
    store: FlowStore,
    outbox: Vec<FlowOutgoing>,
}

impl PluginFlows {
    /// Creates an empty flow host.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            store: FlowStore::new(),
            outbox: Vec::new(),
        }
    }

    /// Handles `ui/flow/open` from `plugin`.
    pub fn handle_open(
        &mut self,
        plugin: &str,
        params: UiFlowOpenParams,
    ) -> Result<(UiFlowOpenResult, Option<FlowJumpTarget>), ResponseError> {
        let spec = FlowOpenSpec {
            title: params.title,
            nodes: map_nodes(params.nodes),
            edges: map_edges(params.edges),
            active: params.active,
            mode: from_proto_mode(params.mode),
        };
        let id = self
            .store
            .open(plugin, spec)
            .map_err(|e| flow_err_to_rpc(&e))?;
        Ok((UiFlowOpenResult { flow: FlowId(id) }, self.active_jump()))
    }

    /// Handles `ui/flow/update` from `plugin` (full replace or incremental patch).
    pub fn handle_update(
        &mut self,
        plugin: &str,
        params: UiFlowUpdateParams,
    ) -> Result<Option<FlowJumpTarget>, ResponseError> {
        let before = self
            .store
            .get(params.flow.0)
            .map(|s| (s.active_node.clone(), s.active_target().clone()));
        let spec = FlowUpdateSpec {
            title: params.title,
            nodes: params.nodes.map(map_nodes),
            edges: params.edges.map(map_edges),
            upsert_nodes: map_nodes(params.upsert_nodes),
            upsert_edges: map_edges(params.upsert_edges),
            remove_nodes: params.remove_nodes,
            active: params.active,
            mode: params.mode.map(from_proto_mode),
        };
        self.store
            .update(plugin, params.flow.0, spec)
            .map_err(|e| flow_err_to_rpc(&e))?;
        let jump = self.store.get(params.flow.0).and_then(|s| {
            let changed = before.is_none_or(|(prev_node, prev_target)| {
                prev_node != s.active_node || prev_target != *s.active_target()
            });
            changed
                .then(|| jump_target_from(s.active_target()))
                .flatten()
        });
        Ok(jump)
    }

    /// Handles `ui/flow/focus` from `plugin`.
    pub fn handle_focus(
        &mut self,
        plugin: &str,
        params: &UiFlowFocusParams,
    ) -> Result<Option<FlowJumpTarget>, ResponseError> {
        self.store
            .focus(
                plugin,
                params.flow.0,
                params.node.as_deref(),
                params.mode.map(from_proto_mode),
            )
            .map_err(|e| flow_err_to_rpc(&e))?;
        Ok(self.active_jump())
    }

    /// Handles `ui/flow/close` from `plugin`.
    pub fn handle_close(
        &mut self,
        plugin: &str,
        params: UiFlowCloseParams,
    ) -> Result<(), ResponseError> {
        self.store
            .close(plugin, params.flow.0)
            .map_err(|e| flow_err_to_rpc(&e))
    }

    /// Handles a keyboard event while a flow overlay is open.
    pub fn handle_key(&mut self, key: KeyPress) -> FlowKeyOutcome {
        let key = key.normalized();
        if self.store.is_empty() {
            return FlowKeyOutcome::default();
        }
        if self.is_input_active() {
            return self.handle_input_key(key);
        }
        let plain = !key.modifiers.ctrl && !key.modifiers.alt;
        if key.code == KeyCode::Esc || (plain && key.code == KeyCode::Char('q')) {
            if let Some((plugin, id)) = self.store.close_active() {
                self.outbox.push(FlowOutgoing::Closed {
                    plugin,
                    params: UiFlowClosedParams { flow: FlowId(id) },
                });
            }
            return FlowKeyOutcome::handled(None, true);
        }
        let Some(session) = self.store.active_mut() else {
            return FlowKeyOutcome::default();
        };
        if plain && key.code == KeyCode::Char('m') {
            session.toggle_mode();
            return FlowKeyOutcome::handled(None, true);
        }
        let moved = if matches!(key.code, KeyCode::Down | KeyCode::Right)
            || (plain && matches!(key.code, KeyCode::Char('n' | 'j' | 'l')))
        {
            Some(session.next_step())
        } else if matches!(key.code, KeyCode::Up | KeyCode::Left)
            || (plain && matches!(key.code, KeyCode::Char('p' | 'k' | 'h')))
        {
            Some(session.prev_step())
        } else if plain && let KeyCode::Char(d @ '1'..='9') = key.code {
            Some(session.follow_branch(usize::from((d as u8) - b'1')))
        } else {
            None
        };
        if let Some(changed) = moved {
            let jump = changed
                .then(|| jump_target_from(session.active_target()))
                .flatten();
            return FlowKeyOutcome::handled(jump, changed);
        }
        if plain && let KeyCode::Char(ch) = key.code {
            if let Some(event) = session.trigger_action_key(ch) {
                self.push_action_event(event);
                return FlowKeyOutcome::handled(None, true);
            }
            if session.input.is_some() {
                return FlowKeyOutcome::handled(None, true);
            }
        }
        FlowKeyOutcome::default()
    }

    fn handle_input_key(&mut self, key: KeyPress) -> FlowKeyOutcome {
        let Some(session) = self.store.active_mut() else {
            return FlowKeyOutcome::default();
        };
        let plain = !key.modifiers.ctrl && !key.modifiers.alt;
        let redraw = match key.code {
            KeyCode::Esc => session.input_cancel(),
            KeyCode::Enter => session
                .input_submit()
                .map(|event| self.push_action_event(event))
                .is_some(),
            KeyCode::Backspace => session.input_backspace(),
            KeyCode::Left => session.input_move_left(),
            KeyCode::Right => session.input_move_right(),
            KeyCode::Char(ch) if plain => session.input_insert_char(ch),
            _ => false,
        };
        FlowKeyOutcome::handled(None, redraw)
    }

    /// Handles a mouse click in `Map` mode: selects the clicked box and returns its jump target.
    pub fn handle_map_click(
        &mut self,
        cols: u16,
        rows: u16,
        col: u16,
        row: u16,
    ) -> Option<FlowJumpTarget> {
        let snap = self.store.active_snapshot()?;
        let clicked = hit_test_flow_map(&snap, cols, rows, col, row)?.to_owned();
        let session = self.store.active_mut()?;
        session.select_node(&clicked);
        jump_target_from(session.active_target())
    }

    /// Returns clickable code anchors ("code as button") for `path`.
    #[must_use]
    pub fn anchors_for_buffer(&self, path: &Path) -> Vec<CodeAnchor> {
        self.store.anchors_for_buffer(path)
    }

    /// Activates the flow node anchored at `(path, line)` when the user clicks or moves cursor there.
    pub fn activate_at_buffer_line(&mut self, path: &Path, line: usize) -> Option<FlowJumpTarget> {
        let (flow_id, node_id) = self.store.find_at_buffer_line(path, line)?;
        let node_id = node_id.to_owned();
        self.store.activate_node(flow_id, &node_id);
        self.active_jump()
    }

    /// Activates the flow node anchored at a review file/hunk.
    pub fn activate_at_review_hunk(
        &mut self,
        review: ReviewId,
        file: &Path,
        hunk: Option<usize>,
    ) -> Option<FlowJumpTarget> {
        let (flow_id, node_id) = self.store.find_at_review_hunk(review.0, file, hunk)?;
        let node_id = node_id.to_owned();
        self.store.activate_node(flow_id, &node_id);
        self.active_jump()
    }

    /// Drops every flow owned by `plugin` (on crash or stop). Returns `true` if any closed.
    pub fn drop_plugin(&mut self, plugin: &str) -> bool {
        self.store.drop_plugin(plugin) > 0
    }

    /// Drains queued outgoing notifications (`ui/flow/action`, `ui/flow/closed`).
    pub fn take_outgoing(&mut self) -> Vec<FlowOutgoing> {
        std::mem::take(&mut self.outbox)
    }

    /// Whether any flow overlay is currently open.
    #[must_use]
    pub fn has_open(&self) -> bool {
        !self.store.is_empty()
    }

    /// Whether the active flow's inline reply prompt is currently capturing text.
    #[must_use]
    pub fn is_input_active(&self) -> bool {
        self.store.active().is_some_and(|s| s.input.is_some())
    }

    /// Plugins that currently own at least one open flow.
    #[must_use]
    pub fn owners(&self) -> BTreeSet<&str> {
        self.store.owners()
    }

    /// Frontend-agnostic snapshot of the active flow overlay, if any.
    #[must_use]
    pub fn active_snapshot(&self) -> Option<FlowSnapshot> {
        self.store.active_snapshot()
    }

    /// Renders the active flow overlay onto `grid` using `theme`.
    pub fn render(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if let Some(snapshot) = self.store.active_snapshot() {
            render_flow(&snapshot, grid, theme);
        }
    }

    fn active_jump(&self) -> Option<FlowJumpTarget> {
        self.store
            .active()
            .and_then(|s| jump_target_from(s.active_target()))
    }

    fn push_action_event(&mut self, event: FlowActionEvent) {
        self.outbox.push(FlowOutgoing::Action {
            plugin: event.plugin,
            params: UiFlowActionParams {
                flow: FlowId(event.flow),
                node: event.node,
                action: event.action,
                text: event.text,
            },
        });
    }
}

fn flow_err_to_rpc(err: &FlowError) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, err.to_string())
}

const fn from_proto_mode(mode: ProtoFlowViewMode) -> FlowViewMode {
    match mode {
        ProtoFlowViewMode::Step => FlowViewMode::Step,
        ProtoFlowViewMode::Map => FlowViewMode::Map,
    }
}

fn from_proto_node(node: ProtoFlowNode) -> FlowNodeState {
    let kind = match node.kind {
        ProtoFlowNodeKind::Explain => FlowNodeKind::Explain,
        ProtoFlowNodeKind::Risk => FlowNodeKind::Risk,
        ProtoFlowNodeKind::Question => FlowNodeKind::Question,
        ProtoFlowNodeKind::Tip => FlowNodeKind::Tip,
    };
    let target = match node.target {
        ProtoFlowTarget::Buffer {
            path,
            line,
            end_line,
        } => FlowTarget::Buffer {
            path: PathBuf::from(path),
            line,
            end_line,
        },
        ProtoFlowTarget::Review {
            review,
            file,
            hunk,
            layout,
        } => FlowTarget::Review {
            review: review.0,
            file: file.map(PathBuf::from),
            hunk,
            layout: layout.map(|l| match l {
                ReviewLayout::SideBySide => FlowReviewLayout::SideBySide,
                ReviewLayout::Inline => FlowReviewLayout::Inline,
            }),
        },
        ProtoFlowTarget::View { view, line } => FlowTarget::View { view: view.0, line },
        ProtoFlowTarget::None => FlowTarget::None,
    };
    FlowNodeState {
        id: node.id,
        title: node.title,
        body: node.body,
        kind,
        target,
        actions: node
            .actions
            .into_iter()
            .map(|a: ProtoFlowAction| FlowActionState {
                id: a.id,
                label: a.label,
                key: a.key,
                input: a.input,
                placeholder: a.placeholder,
            })
            .collect(),
    }
}

fn map_nodes(nodes: Vec<ProtoFlowNode>) -> Vec<FlowNodeState> {
    nodes.into_iter().map(from_proto_node).collect()
}

fn map_edges(edges: Vec<ProtoFlowEdge>) -> Vec<FlowEdgeState> {
    edges
        .into_iter()
        .map(|edge| FlowEdgeState {
            from: edge.from,
            to: edge.to,
            label: edge.label,
        })
        .collect()
}

fn jump_target_from(target: &FlowTarget) -> Option<FlowJumpTarget> {
    match target {
        FlowTarget::Buffer {
            path,
            line,
            end_line,
        } => Some(FlowJumpTarget::Buffer {
            path: path.clone(),
            line: *line,
            end_line: *end_line,
        }),
        FlowTarget::Review {
            review,
            file,
            hunk,
            layout,
        } => Some(FlowJumpTarget::Review {
            review: ReviewId(*review),
            file: file.clone(),
            hunk: *hunk,
            layout: layout.map(|l| match l {
                FlowReviewLayout::SideBySide => ReviewLayout::SideBySide,
                FlowReviewLayout::Inline => ReviewLayout::Inline,
            }),
        }),
        FlowTarget::View { view, line } => Some(FlowJumpTarget::View {
            view: ViewId(*view),
            line: *line,
        }),
        FlowTarget::None => None,
    }
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod tests;
