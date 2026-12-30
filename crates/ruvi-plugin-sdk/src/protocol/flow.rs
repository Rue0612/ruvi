//! Composable `ui/flow` overlay types: linear walkthroughs and branching
//! code-explanation / bug-hunting flowcharts.

use serde::{Deserialize, Serialize};

use super::flow_layout::{FlowColumn, FlowLayout, FlowMapAction};
use super::review::{ReviewId, ReviewLayout, ReviewSide};
use super::ui::ViewId;

/// Identifier of an open `ui/flow` overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FlowId(pub u64);

/// Semantic tone of a [`FlowNode`], mapped to theme colors by Ruvi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowNodeKind {
    /// General explanation of code or architecture.
    #[default]
    Explain,
    /// Potential bug, security issue, or subtle hazard.
    Risk,
    /// Open question for the user.
    Question,
    /// Practical tip or shortcut.
    Tip,
}

/// Semantic style role for flow edges and layer filter pills, mapped strictly
/// to `UiTheme` keys by Ruvi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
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

/// The border of a [`FlowCard`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowBorder {
    /// A filled card with a bar on its left.
    #[default]
    None,
    /// Two lines.
    Double,
    /// Round corners.
    Rounded,
    /// A dashed line.
    Dashed,
    /// One plain line, square corners.
    Square,
    /// A folder: a tab with the card's label over a tinted body, no line
    /// around it.
    Folder,
}

/// A run of text of a [`FlowCard`] with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowSpan {
    /// Text; control characters are dropped.
    #[serde(default)]
    pub text: String,
    /// Style of the text.
    #[serde(default)]
    pub style: FlowStyle,
    /// In a card's lines: it and what follows go to the right end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub right: bool,
    /// In a card's lines: a bar before the text, in the line's free room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<FlowProgress>,
}

/// How far something is, drawn as a bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowProgress {
    /// Steps done.
    pub done: u32,
    /// All steps.
    pub total: u32,
}

/// What a node of an `around` map shows beside its title.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCard {
    /// What the node is (`PROJECT`).
    #[serde(default)]
    pub label: String,
    /// The border, which tells one kind of node from another.
    #[serde(default)]
    pub border: FlowBorder,
    /// Style of the border or bar.
    #[serde(default)]
    pub style: FlowStyle,
    /// Shown at the right end of the title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<FlowSpan>,
    /// The lines under the title.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Vec<FlowSpan>>,
    /// Name of the map the card is on; without one, the outer map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    /// Its fixed place on that map. Without one it takes the free place
    /// nearest to the middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<FlowPlace>,
    /// Name of the map it opens. Several cards may open the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<String>,
}

/// A place on an `around` map, counted from the card in the middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowPlace {
    /// Columns to the right; negative to the left.
    pub column: i16,
    /// Rows down; negative up.
    pub row: i16,
}

/// The two ends of an edge to remove.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowEdgeEnds {
    /// Source node id.
    pub from: String,
    /// Destination node id.
    pub to: String,
}

/// Tri-state update for [`UiFlowUpdateParams::active_filter`]: omitted keeps
/// the current filter, `null` clears back to all, and a string activates that
/// layer filter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FlowFilterUpdate {
    /// Leave the active layer filter unchanged (field omitted in JSON).
    #[default]
    Keep,
    /// Clear the active layer filter to show all nodes and edges (`null` in JSON).
    Clear,
    /// Activate the named layer filter id.
    Set(String),
}

impl FlowFilterUpdate {
    const fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }
}

impl Serialize for FlowFilterUpdate {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Keep | Self::Clear => serializer.serialize_none(),
            Self::Set(id) => serializer.serialize_some(id),
        }
    }
}

impl<'de> Deserialize<'de> for FlowFilterUpdate {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Option::<String>::deserialize(deserializer)? {
            None => Self::Clear,
            Some(id) => Self::Set(id),
        })
    }
}

/// Interactive layer filter pill shown at the top of `Map` mode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowFilter {
    /// Tag identifier matched against node and edge `tags`.
    pub id: String,
    /// Short user-facing pill label.
    pub label: String,
    /// Optional theme style role for the filter pill and legend.
    #[serde(default)]
    pub style: FlowStyle,
}

/// What a group box of `Map` mode counts. Ruvi counts the group's nodes
/// that are not `risk` out of all of them, and colors the box from them;
/// the plugin only names what is counted, so it cannot show a false count.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowGroup {
    /// The [`FlowNode::group`] label of the group.
    pub label: String,
    /// What the nodes that are not `risk` are, shown after the count (for
    /// example `Red→Green` in `Tests · 5/6 Red→Green`).
    pub count_label: String,
}

/// Where a [`FlowNode`] anchors in the editor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum FlowTarget {
    /// Anchor to a line or line range in a file/buffer ("code as button").
    Buffer {
        /// Target file path.
        path: String,
        /// 0-based start line.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<usize>,
        /// 0-based inclusive end line.
        #[serde(default, rename = "endLine", skip_serializing_if = "Option::is_none")]
        end_line: Option<usize>,
    },
    /// Anchor to a file/hunk inside an open review session.
    Review {
        /// Target review session.
        review: ReviewId,
        /// Optional file path inside the review.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        /// Optional 0-based hunk index.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hunk: Option<usize>,
        /// 0-based first line of `file` the node is about. Not with `hunk`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<usize>,
        /// 0-based inclusive last line; `line` when left out.
        #[serde(default, rename = "endLine", skip_serializing_if = "Option::is_none")]
        end_line: Option<usize>,
        /// The text `line` and `endLine` count in: the new one when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        side: Option<ReviewSide>,
        /// Optional layout switch (`side_by_side` or `inline`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout: Option<ReviewLayout>,
    },
    /// Anchor to a line inside an open plugin view.
    View {
        /// Target plugin view.
        view: ViewId,
        /// Optional 0-based line inside the view.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<usize>,
    },
    /// Unanchored node (overview or summary card).
    #[default]
    None,
}

/// An interactive button/action on a [`FlowNode`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowAction {
    /// Action identifier returned in `ui/flow/action`.
    pub id: String,
    /// Short label shown to the user.
    pub label: String,
    /// Optional single-letter shortcut key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<char>,
    /// When `true`, Ruvi opens an inline text input before emitting `ui/flow/action`.
    #[serde(default)]
    pub input: bool,
    /// Optional placeholder shown when `input` is `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// In the menu of a card: the heading over it, and over the actions
    /// after it that have the same one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

/// One node in a `ui/flow` graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowNode {
    /// Unique node id within the flow.
    pub id: String,
    /// Short heading.
    pub title: String,
    /// Concise body text (1-2 sentences recommended).
    #[serde(default)]
    pub body: String,
    /// Semantic kind (maps to theme colors).
    #[serde(default)]
    pub kind: FlowNodeKind,
    /// Optional editor/review/view anchor.
    #[serde(default)]
    pub target: FlowTarget,
    /// Interactive actions offered on this node.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<FlowAction>,
    /// Optional visual zone/subgraph group label for `Map` mode, or the
    /// column of the board the node is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Optional layer filter tags matched against [`FlowFilter::id`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// What the node shows on an `around` map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<FlowCard>,
}

/// Directed edge connecting two nodes in a `ui/flow` graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowEdge {
    /// Source node id.
    pub from: String,
    /// Destination node id.
    pub to: String,
    /// Optional branch/transition label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Optional layer filter tags matched against [`FlowFilter::id`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Optional theme style role for this edge in `Map` mode.
    #[serde(default)]
    pub style: FlowStyle,
}

/// Display mode of a `ui/flow` overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowViewMode {
    /// Step-by-step card view over the active node.
    #[default]
    Step,
    /// Bird's-eye flowchart map view.
    Map,
}

/// `ui/flow/open` parameters (Plugin → Ruvi).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiFlowOpenParams {
    /// Optional flow title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Initial nodes.
    pub nodes: Vec<FlowNode>,
    /// Directed edges connecting nodes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<FlowEdge>,
    /// Initial active node id (defaults to the first node).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// Initial view mode (`step` by default).
    #[serde(default)]
    pub mode: FlowViewMode,
    /// Optional interactive layer filters rendered as pills in `Map` mode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<FlowFilter>,
    /// Optional initially selected [`FlowFilter::id`] (`None` means show all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_filter: Option<String>,
    /// Optional counts shown on group boxes in `Map` mode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<FlowGroup>,
    /// How the map places the nodes.
    #[serde(default)]
    pub layout: FlowLayout,
    /// The columns of the flow's board, from left to right. An `around` map
    /// that has them can also be seen as a board.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<FlowColumn>,
    /// The line over an `around` map, such as its counts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summary: Vec<FlowSpan>,
    /// There is something behind an `around` map: going out of its outer
    /// map closes it, as `q` does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub back: bool,
    /// What can be done with the whole `tree` map.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<FlowMapAction>,
}

/// `ui/flow/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFlowOpenResult {
    /// Identifier of the new flow overlay.
    pub flow: FlowId,
}

/// `ui/flow/update` parameters (Plugin → Ruvi): supports either full
/// replacement (`nodes`/`edges`) or incremental mutations
/// (`upsertNodes`/`upsertEdges`/`removeNodes`/`removeEdges`), plus optional
/// `active`/`mode`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiFlowUpdateParams {
    /// Flow to update.
    pub flow: FlowId,
    /// Replace title when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Replace all nodes when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<FlowNode>>,
    /// Replace all edges when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges: Option<Vec<FlowEdge>>,
    /// Insert or replace individual nodes by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upsert_nodes: Vec<FlowNode>,
    /// Insert or replace edges matching `(from, to)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upsert_edges: Vec<FlowEdge>,
    /// Remove nodes by id (and any incident edges).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_nodes: Vec<String>,
    /// Remove edges by their two ends, before `upsertEdges`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_edges: Vec<FlowEdgeEnds>,
    /// Set active node id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// Switch view mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<FlowViewMode>,
    /// Replace layer filters when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filters: Option<Vec<FlowFilter>>,
    /// Set active layer filter (`null` resets to show all; omitted keeps current).
    #[serde(default, skip_serializing_if = "FlowFilterUpdate::is_keep")]
    pub active_filter: FlowFilterUpdate,
    /// Replace the counts on group boxes when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<FlowGroup>>,
    /// Replace the columns of the board when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<FlowColumn>>,
    /// Replace the line over an `around` map when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<Vec<FlowSpan>>,
    /// Replace the actions of the whole map when `Some`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<FlowMapAction>>,
}

/// `ui/flow/focus` parameters (Plugin → Ruvi).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiFlowFocusParams {
    /// Flow to focus.
    pub flow: FlowId,
    /// Optional node id to jump to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Optional view mode switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<FlowViewMode>,
}

/// `ui/flow/close` parameters (Plugin → Ruvi).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFlowCloseParams {
    /// Flow to close.
    pub flow: FlowId,
}

/// `ui/flow/action` notification (Ruvi → Plugin).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiFlowActionParams {
    /// Flow that emitted the action.
    pub flow: FlowId,
    /// Node of the action; `None` for one of the whole map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Triggered [`FlowAction::id`] or [`FlowMapAction::id`].
    pub action: String,
    /// Inline text entered by the user when [`FlowAction::input`] was `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// `ui/flow/closed` notification (Ruvi → Plugin): sent when the user closes
/// the flow overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFlowClosedParams {
    /// Flow that was closed.
    pub flow: FlowId,
}
