//! Protocol-to-core conversions for external-plugin `ui/flow` overlays.

use std::path::PathBuf;

use ruvi_core::flow::{
    FlowActionState, FlowEdgeState, FlowError, FlowNodeKind, FlowNodeState, FlowReviewLayout,
    FlowTarget, FlowViewMode,
};
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    FlowAction as ProtoFlowAction, FlowEdge as ProtoFlowEdge, FlowNode as ProtoFlowNode,
    FlowNodeKind as ProtoFlowNodeKind, FlowTarget as ProtoFlowTarget,
    FlowViewMode as ProtoFlowViewMode, ReviewId, ReviewLayout, ViewId,
};

use super::FlowJumpTarget;

pub(super) fn flow_err_to_rpc(err: &FlowError) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, err.to_string())
}

pub(super) const fn from_proto_mode(mode: ProtoFlowViewMode) -> FlowViewMode {
    match mode {
        ProtoFlowViewMode::Step => FlowViewMode::Step,
        ProtoFlowViewMode::Map => FlowViewMode::Map,
    }
}

pub(super) fn map_nodes(nodes: Vec<ProtoFlowNode>) -> Vec<FlowNodeState> {
    nodes.into_iter().map(from_proto_node).collect()
}

pub(super) fn map_edges(edges: Vec<ProtoFlowEdge>) -> Vec<FlowEdgeState> {
    edges
        .into_iter()
        .map(|edge| FlowEdgeState {
            from: edge.from,
            to: edge.to,
            label: edge.label,
        })
        .collect()
}

pub(super) fn jump_target_from(target: &FlowTarget) -> Option<FlowJumpTarget> {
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
