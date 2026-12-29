//! Core types, constants, and error definitions for the `ui/flow` overlay engine.

use std::path::PathBuf;

use thiserror::Error;

use super::card::{FlowCardState, FlowColumnState, FlowLayout, FlowSpan};
use super::map_actions::FlowMapActionState;
use crate::review::DiffSide;

/// Most concurrent flows one plugin may keep open at once.
pub const MAX_FLOWS_PER_PLUGIN: usize = 8;
/// Most nodes allowed in a single flow graph.
pub const MAX_FLOW_NODES: usize = 64;
/// Most directed edges allowed in a single flow graph.
pub const MAX_FLOW_EDGES: usize = 128;
/// Most nodes allowed in an [`FlowLayout::Around`] map, its inner maps
/// included.
pub const MAX_CARD_NODES: usize = 512;
/// Most edges allowed in an [`FlowLayout::Around`] map.
pub const MAX_CARD_EDGES: usize = 1024;
/// Most interactive actions allowed on a single node.
pub const MAX_FLOW_ACTIONS: usize = 8;
/// Most actions allowed per [`FlowNodeState`] of a [`FlowLayout::Around`]
/// map, whose menu lists them.
pub const MAX_CARD_ACTIONS: usize = 16;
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
/// Most columns a board may name.
pub const MAX_FLOW_COLUMNS: usize = 12;
/// Most layer tags allowed on a single node or edge.
pub const MAX_FLOW_TAGS: usize = 8;
/// Maximum character length of a layer tag or filter identifier.
pub const MAX_TAG_CHARS: usize = 32;
/// Maximum character length of a node visual group label.
pub const MAX_GROUP_CHARS: usize = 48;
/// Maximum character length of a layer filter pill label.
pub const MAX_FILTER_LABEL_CHARS: usize = 24;
/// Maximum character length of what a group box counts (`Red→Green`).
pub const MAX_COUNT_LABEL_CHARS: usize = 24;
/// What the id of a node Ruvi itself added to a plugin's flow starts with.
/// No plugin may use it.
pub const HOST_NODE_PREFIX: &str = "ruvi:";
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
    /// Secondary, dimmed text.
    Muted,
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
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

/// Lines of a reviewed file, 0-based and inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlowLines {
    /// First line.
    pub first: usize,
    /// Last line.
    pub last: usize,
    /// The text they count in.
    pub side: DiffSide,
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
        /// The lines of `file` the node is about (decision 0028).
        lines: Option<FlowLines>,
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
    /// The heading it is under in a card's menu.
    pub section: Option<String>,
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
    /// What the node shows on an [`FlowLayout::Around`] map.
    pub card: Option<FlowCardState>,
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
    /// What group boxes count.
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
    /// Remove the edges matching `(from, to)`.
    pub remove_edges: Vec<(String, String)>,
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
    /// Replace what group boxes count when `Some`.
    pub groups: Option<Vec<FlowGroupState>>,
    /// Replace the columns of the board when `Some`.
    pub columns: Option<Vec<FlowColumnState>>,
    /// Replace the line over an [`FlowLayout::Around`] map when `Some`.
    pub summary: Option<Vec<FlowSpan>>,
    /// Replace the actions of the whole map when `Some`.
    pub map_actions: Option<Vec<FlowMapActionState>>,
}

/// What the box of the group `label` counts: its nodes that are not
/// [`FlowNodeKind::Risk`], named `count_label`, out of all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowGroupState {
    /// The group's label, as nodes carry it.
    pub label: String,
    /// What the counted nodes are (`Red→Green`).
    pub count_label: String,
}

/// Most nodes and edges of a flow with `layout`.
pub(super) const fn limits(layout: FlowLayout) -> (usize, usize) {
    match layout {
        FlowLayout::Tree => (MAX_FLOW_NODES, MAX_FLOW_EDGES),
        FlowLayout::Around | FlowLayout::Columns => (MAX_CARD_NODES, MAX_CARD_EDGES),
    }
}

/// Most actions of a node of a flow with `layout`.
pub(super) const fn max_actions(layout: FlowLayout) -> usize {
    match layout {
        FlowLayout::Tree => MAX_FLOW_ACTIONS,
        FlowLayout::Around | FlowLayout::Columns => MAX_CARD_ACTIONS,
    }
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
    /// Node count exceeded what the layout allows.
    #[error("flow may have at most {0} nodes")]
    TooManyNodes(usize),
    /// Edge count exceeded what the layout allows.
    #[error("flow may have at most {0} edges")]
    TooManyEdges(usize),
    /// A card is further than [`super::MAX_PLACE`] from the middle.
    #[error(
        "a card's place may be at most {} columns or rows from the middle",
        super::MAX_PLACE
    )]
    PlaceTooFar,
    /// Action count on a node exceeded what the layout allows.
    #[error("node `{0}` may have at most {1} actions")]
    TooManyActions(String, usize),
    /// More actions of a whole map than [`MAX_FLOW_ACTIONS`].
    #[error("a map may have at most {MAX_FLOW_ACTIONS} actions")]
    TooManyMapActions,
    /// Actions of a whole map on one of cards, whose actions its cards have.
    #[error("only a `tree` map has `actions`: give them to the cards")]
    MapActionsOnCards,
    /// Duplicate or empty identifier.
    #[error("invalid or duplicate id `{0}`")]
    InvalidId(String),
    /// A review target whose lines can't be looked up.
    #[error(
        "the review target of `{0}` needs `file` with `line`, no `hunk`, and `endLine` not before `line`"
    )]
    InvalidLines(String),
    /// Field exceeded its character limit.
    #[error("{field} exceeds maximum length of {max} characters")]
    TextTooLong {
        /// Name of the offending field.
        field: &'static str,
        /// Allowed character limit.
        max: usize,
    },
    /// A card or summary has more lines or runs of text than allowed.
    #[error("{0} has too many lines or runs of text")]
    TooMuchText(&'static str),
    /// Reference to a node id that does not exist in the flow.
    #[error("unknown node `{0}`")]
    UnknownNode(String),
    /// Layer filter count exceeded [`MAX_FLOW_FILTERS`].
    #[error("flow may have at most {MAX_FLOW_FILTERS} layer filters")]
    TooManyFilters,
    /// Column count exceeded [`MAX_FLOW_COLUMNS`].
    #[error("flow may have at most {MAX_FLOW_COLUMNS} columns")]
    TooManyColumns,
    /// Tag count on a node or edge exceeded [`MAX_FLOW_TAGS`].
    #[error("`{0}` may have at most {MAX_FLOW_TAGS} tags")]
    TooManyTags(String),
    /// Reference to a filter id that does not exist in `filters`.
    #[error("unknown layer filter `{0}`")]
    UnknownFilter(String),
}
