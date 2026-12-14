//! Composable `ui/flow` overlay types: linear walkthroughs and branching
//! code-explanation / bug-hunting flowcharts.

use serde::{Deserialize, Serialize};

use super::review::{ReviewId, ReviewLayout};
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
}

/// `ui/flow/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFlowOpenResult {
    /// Identifier of the new flow overlay.
    pub flow: FlowId,
}

/// `ui/flow/update` parameters (Plugin → Ruvi): supports either full
/// replacement (`nodes`/`edges`) or incremental mutations
/// (`upsertNodes`/`upsertEdges`/`removeNodes`), plus optional `active`/`mode`.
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
    /// Set active node id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
    /// Switch view mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<FlowViewMode>,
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
    /// Node id where the action was triggered.
    pub node: String,
    /// Triggered [`FlowAction::id`].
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
