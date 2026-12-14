//! Core types, constants, and error definitions for the `ui/flow` overlay engine.

use std::path::PathBuf;

use thiserror::Error;

/// Most concurrent flows one plugin may keep open at once.
pub const MAX_FLOWS_PER_PLUGIN: usize = 8;
/// Most nodes allowed in a single flow graph.
pub const MAX_FLOW_NODES: usize = 64;
/// Most directed edges allowed in a single flow graph.
pub const MAX_FLOW_EDGES: usize = 128;
/// Most interactive actions allowed on a single node.
pub const MAX_FLOW_ACTIONS: usize = 8;
/// Maximum character length of a flow title.
pub const MAX_FLOW_TITLE_CHARS: usize = 80;
/// Maximum character length of a node title.
pub const MAX_NODE_TITLE_CHARS: usize = 80;
/// Maximum character length of a node body.
pub const MAX_NODE_BODY_CHARS: usize = 512;
/// Maximum character length of an action label or placeholder.
pub const MAX_ACTION_LABEL_CHARS: usize = 48;
/// Maximum character length of an edge label.
pub const MAX_EDGE_LABEL_CHARS: usize = 32;
/// Maximum character length of an inline reply input buffer.
pub const MAX_INPUT_CHARS: usize = 512;
/// Most layer filter pills allowed in a single flow graph.
pub const MAX_FLOW_FILTERS: usize = 12;
/// Most layer tags allowed on a single node or edge.
pub const MAX_FLOW_TAGS: usize = 8;
/// Maximum character length of a layer tag or filter identifier.
pub const MAX_TAG_CHARS: usize = 32;
/// Maximum character length of a node visual group label.
pub const MAX_GROUP_CHARS: usize = 48;
/// Maximum character length of a layer filter pill label.
pub const MAX_FILTER_LABEL_CHARS: usize = 24;
/// Anti-spoofing prefix prepended to every plugin flow title.
pub const FLOW_TITLE_PREFIX: &str = "Plugin ";

/// Semantic style role for flow edges and layer filter pills, mapped to theme
/// colors by frontends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowStyle {
    /// Neutral default styling.
    #[default]
    Default,
    /// Accent highlight.
    Accent,
    /// Positive / safe / added path.
    Ok,
    /// Informational path.
    Info,
    /// Warning / caution path.
    Warn,
    /// High-risk / error / security boundary path.
    Risk,
}

/// Tri-state update for the active layer filter in [`FlowUpdateSpec`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FlowFilterUpdate {
    /// Leave the active layer filter unchanged.
    #[default]
    Keep,
    /// Clear the active layer filter to show all nodes and edges.
    Clear,
    /// Activate the named layer filter id.
    Set(String),
}

/// Interactive layer filter pill shown in `Map` mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowFilterState {
    /// Tag identifier matched against node and edge `tags`.
    pub id: String,
    /// User-facing pill label.
    pub label: String,
    /// Theme style role.
    pub style: FlowStyle,
}

/// Semantic tone of a flow node, mapped to theme colors by frontends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowNodeKind {
    /// General explanation of code or architecture.
    #[default]
    Explain,
    /// Potential bug, security hazard, or subtle edge case.
    Risk,
    /// Open question for the user.
    Question,
    /// Practical tip or shortcut.
    Tip,
}

/// Display mode of a flow overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowViewMode {
    /// Compact floating step card for the active node.
    #[default]
    Step,
    /// Bird's-eye branching flowchart overview.
    Map,
}

/// Review diff layout requested by a review anchor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlowReviewLayout {
    /// Side-by-side old/new diff panes.
    #[default]
    SideBySide,
    /// Unified inline diff view.
    Inline,
}

/// Where a flow node anchors in the editor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FlowTarget {
    /// Anchor to a line or inclusive line range in a file/buffer.
    Buffer {
        /// Target file path.
        path: PathBuf,
        /// 0-based start line.
        line: Option<usize>,
        /// 0-based inclusive end line.
        end_line: Option<usize>,
    },
    /// Anchor to a file/hunk inside an open review session.
    Review {
        /// Target review session id.
        review: u64,
        /// Optional file path inside the review.
        file: Option<PathBuf>,
        /// Optional 0-based hunk index.
        hunk: Option<usize>,
        /// Optional review layout switch.
        layout: Option<FlowReviewLayout>,
    },
    /// Anchor to a line inside an open plugin view.
    View {
        /// Target plugin view id.
        view: u64,
        /// Optional 0-based line inside the view.
        line: Option<usize>,
    },
    /// Unanchored node (overview or summary card).
    #[default]
    None,
}

/// An interactive button/action offered on a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowActionState {
    /// Action identifier returned to the plugin.
    pub id: String,
    /// Short user-facing label.
    pub label: String,
    /// Optional single-letter shortcut key.
    pub key: Option<char>,
    /// Whether triggering this action opens an inline reply prompt first.
    pub input: bool,
    /// Optional placeholder shown when `input` is `true`.
    pub placeholder: Option<String>,
}

/// One node inside a flow graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowNodeState {
    /// Unique node identifier within the flow.
    pub id: String,
    /// Short heading.
    pub title: String,
    /// Concise explanation text.
    pub body: String,
    /// Semantic tone.
    pub kind: FlowNodeKind,
    /// Optional code/review/view anchor.
    pub target: FlowTarget,
    /// Interactive actions offered on this node.
    pub actions: Vec<FlowActionState>,
    /// Optional visual zone/subgraph group label for `Map` mode.
    pub group: Option<String>,
    /// Optional layer filter tags matched against [`FlowFilterState::id`].
    pub tags: Vec<String>,
}

/// Directed edge between two nodes in a flow graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowEdgeState {
    /// Source node id.
    pub from: String,
    /// Destination node id.
    pub to: String,
    /// Optional branch label.
    pub label: Option<String>,
    /// Optional layer filter tags matched against [`FlowFilterState::id`].
    pub tags: Vec<String>,
    /// Theme style role for this edge in `Map` mode.
    pub style: FlowStyle,
}

/// Active inline reply prompt state inside a flow card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowInputState {
    /// Action id that opened the inline prompt.
    pub action_id: String,
    /// Placeholder shown while `buffer` is empty.
    pub placeholder: String,
    /// Current user input text.
    pub buffer: String,
    /// Char index of the editing cursor inside `buffer`.
    pub cursor: usize,
}

/// Event emitted when the user triggers a node action (with or without input).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowActionEvent {
    /// Flow id.
    pub flow: u64,
    /// Owning plugin name.
    pub plugin: String,
    /// Active node id when the action was triggered.
    pub node: String,
    /// Triggered action id.
    pub action: String,
    /// Submitted inline text when `input` was `true`.
    pub text: Option<String>,
}

/// A clickable code anchor ("code as button") projected onto a buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeAnchor {
    /// Flow owning the anchor.
    pub flow_id: u64,
    /// Node id anchored to the line range.
    pub node_id: String,
    /// 0-based inclusive start line.
    pub start_line: usize,
    /// 0-based inclusive end line.
    pub end_line: usize,
    /// Semantic node kind (for theme coloring).
    pub kind: FlowNodeKind,
    /// Whether this node is currently active in the flow.
    pub active: bool,
}

/// One positioned node box in the bird's-eye flowchart layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowMapNodeBox {
    /// Node id.
    pub id: String,
    /// Node title.
    pub title: String,
    /// Semantic kind.
    pub kind: FlowNodeKind,
    /// Left column in map-canvas coordinates.
    pub x: usize,
    /// Top row in map-canvas coordinates.
    pub y: usize,
    /// Box width in cells (including borders).
    pub width: usize,
    /// Box height in rows (including borders).
    pub height: usize,
    /// Whether this node is currently selected/active.
    pub selected: bool,
    /// Optional visual zone/subgraph group label.
    pub group: Option<String>,
    /// Whether this node is dimmed by the active layer filter or outside the
    /// active node's direct focus neighborhood.
    pub dimmed: bool,
}

/// One directed connector in the bird's-eye flowchart layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowMapEdgeLine {
    /// Source node id.
    pub from: String,
    /// Destination node id.
    pub to: String,
    /// Optional edge label.
    pub label: Option<String>,
    /// Index of source box in [`FlowMapLayout::boxes`].
    pub from_box: usize,
    /// Index of destination box in [`FlowMapLayout::boxes`].
    pub to_box: usize,
    /// Topological layer of the source box.
    pub from_layer: usize,
    /// Topological layer of the destination box.
    pub to_layer: usize,
    /// Theme style role for this edge.
    pub style: FlowStyle,
    /// Whether this edge is highlighted (matches active filter or touches active node).
    pub highlighted: bool,
    /// Whether this edge is dimmed relative to the highlighted path.
    pub dimmed: bool,
}

/// Deterministic layered flowchart layout for `Map` mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowMapLayout {
    /// Total canvas width in display cells.
    pub width: usize,
    /// Total canvas height in display rows.
    pub height: usize,
    /// Positioned node boxes.
    pub boxes: Vec<FlowMapNodeBox>,
    /// Directed connector edges.
    pub edges: Vec<FlowMapEdgeLine>,
}

impl FlowMapLayout {
    /// Returns the node id whose box covers map-canvas coordinate `(col, row)`.
    #[must_use]
    pub fn hit_test(&self, col: usize, row: usize) -> Option<&str> {
        self.boxes
            .iter()
            .find(|b| col >= b.x && col < b.x + b.width && row >= b.y && row < b.y + b.height)
            .map(|b| b.id.as_str())
    }
}

/// One outgoing branch selectable from the active node in `Step` mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowBranch {
    /// Target node id.
    pub to: String,
    /// Display label (edge label if present, otherwise target node title).
    pub label: String,
}

/// Complete frontend-agnostic render snapshot of an active flow overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowSnapshot {
    /// Flow id.
    pub id: u64,
    /// Owning plugin name.
    pub plugin: String,
    /// Sanitized flow title.
    pub title: String,
    /// Active view mode (`Step` or `Map`).
    pub mode: FlowViewMode,
    /// Currently active node.
    pub active_node: FlowNodeState,
    /// 0-based index of `active_node` in the flow's node list.
    pub active_index: usize,
    /// Total number of nodes in the flow.
    pub total_nodes: usize,
    /// Outgoing branches from `active_node`.
    pub branches: Vec<FlowBranch>,
    /// Whether `prev_step` can navigate to another node.
    pub has_prev: bool,
    /// Whether `next_step` can navigate to another node.
    pub has_next: bool,
    /// Active inline reply prompt, if open.
    pub input: Option<FlowInputState>,
    /// Layer filter pills available in `Map` mode.
    pub filters: Vec<FlowFilterState>,
    /// Currently selected layer filter id (`None` = show all).
    pub active_filter: Option<String>,
    /// Bird's-eye flowchart layout for `Map` mode.
    pub map: FlowMapLayout,
}

impl FlowSnapshot {
    /// Anti-spoofing display title: always prefixed with `Plugin <name>`.
    #[must_use]
    pub fn display_title(&self) -> String {
        super::validate::format_flow_title(&self.plugin, &self.title)
    }
}

/// Parameters for opening a new flow session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowOpenSpec {
    /// Optional flow title.
    pub title: Option<String>,
    /// Initial nodes (must be non-empty).
    pub nodes: Vec<FlowNodeState>,
    /// Initial directed edges.
    pub edges: Vec<FlowEdgeState>,
    /// Initial active node id (defaults to the first node).
    pub active: Option<String>,
    /// Initial display mode.
    pub mode: FlowViewMode,
    /// Optional layer filter pills for `Map` mode.
    pub filters: Vec<FlowFilterState>,
    /// Optional initially selected filter id.
    pub active_filter: Option<String>,
}

/// Parameters for updating an existing flow session (full or incremental).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlowUpdateSpec {
    /// Replace title when `Some`.
    pub title: Option<String>,
    /// Replace all nodes when `Some`.
    pub nodes: Option<Vec<FlowNodeState>>,
    /// Replace all edges when `Some`.
    pub edges: Option<Vec<FlowEdgeState>>,
    /// Insert or replace nodes by id.
    pub upsert_nodes: Vec<FlowNodeState>,
    /// Insert or replace edges matching `(from, to)`.
    pub upsert_edges: Vec<FlowEdgeState>,
    /// Remove nodes by id (and any incident edges).
    pub remove_nodes: Vec<String>,
    /// Set active node id when `Some`.
    pub active: Option<String>,
    /// Switch view mode when `Some`.
    pub mode: Option<FlowViewMode>,
    /// Replace layer filters when `Some`.
    pub filters: Option<Vec<FlowFilterState>>,
    /// Update active filter (`Keep`, `Clear`, or `Set(id)`).
    pub active_filter: FlowFilterUpdate,
}

/// Validation and ownership errors for flow store operations.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FlowError {
    /// Empty or invalid plugin owner name.
    #[error("plugin name must not be empty")]
    EmptyPlugin,
    /// Plugin exceeded [`MAX_FLOWS_PER_PLUGIN`].
    #[error("at most {MAX_FLOWS_PER_PLUGIN} flows may be open per plugin")]
    TooManyFlows,
    /// Flow id does not exist or belongs to another plugin.
    #[error("flow {0} is not open")]
    NotFound(u64),
    /// Flow must contain at least one node.
    #[error("flow must contain at least one node")]
    EmptyNodes,
    /// Node count exceeded [`MAX_FLOW_NODES`].
    #[error("flow may have at most {MAX_FLOW_NODES} nodes")]
    TooManyNodes,
    /// Edge count exceeded [`MAX_FLOW_EDGES`].
    #[error("flow may have at most {MAX_FLOW_EDGES} edges")]
    TooManyEdges,
    /// Action count on a node exceeded [`MAX_FLOW_ACTIONS`].
    #[error("node `{0}` may have at most {MAX_FLOW_ACTIONS} actions")]
    TooManyActions(String),
    /// Duplicate or empty identifier.
    #[error("invalid or duplicate id `{0}`")]
    InvalidId(String),
    /// Field exceeded its character limit.
    #[error("{field} exceeds maximum length of {max} characters")]
    TextTooLong {
        /// Name of the offending field.
        field: &'static str,
        /// Allowed character limit.
        max: usize,
    },
    /// Reference to a node id that does not exist in the flow.
    #[error("unknown node `{0}`")]
    UnknownNode(String),
    /// Layer filter count exceeded [`MAX_FLOW_FILTERS`].
    #[error("flow may have at most {MAX_FLOW_FILTERS} layer filters")]
    TooManyFilters,
    /// Tag count on a node or edge exceeded [`MAX_FLOW_TAGS`].
    #[error("`{0}` may have at most {MAX_FLOW_TAGS} tags")]
    TooManyTags(String),
    /// Reference to a filter id that does not exist in `filters`.
    #[error("unknown layer filter `{0}`")]
    UnknownFilter(String),
}
