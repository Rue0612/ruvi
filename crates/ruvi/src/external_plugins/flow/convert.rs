//! Protocol-to-core conversions for external-plugin `ui/flow` overlays.

use std::path::PathBuf;

use ruvi_core::flow::{
    FlowActionState, FlowBorder, FlowCardState, FlowColumnState, FlowDetail, FlowEdgeState,
    FlowError, FlowFilterState, FlowFilterUpdate, FlowGroupState, FlowLayout, FlowLines,
    FlowMapActionState, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowPlace, FlowProgress,
    FlowReviewLayout, FlowSpan, FlowStyle, FlowTarget, FlowViewMode, ToldPath, ToldStep,
};
use ruvi_core::review::DiffSide;
use ruvi_protocols::jsonrpc::{ResponseError, error_codes};
use ruvi_protocols::plugin::{
    FlowAction as ProtoFlowAction, FlowBorder as ProtoFlowBorder, FlowCard as ProtoFlowCard,
    FlowColumn, FlowDetail as ProtoFlowDetail, FlowEdge as ProtoFlowEdge, FlowEdgeEnds,
    FlowFilter as ProtoFlowFilter, FlowFilterUpdate as ProtoFlowFilterUpdate,
    FlowGroup as ProtoFlowGroup, FlowLayout as ProtoFlowLayout, FlowMapAction,
    FlowNode as ProtoFlowNode, FlowNodeKind as ProtoFlowNodeKind, FlowPath, FlowPathStep,
    FlowSpan as ProtoFlowSpan, FlowStyle as ProtoFlowStyle, FlowTarget as ProtoFlowTarget,
    FlowViewMode as ProtoFlowViewMode, ReviewId, ReviewLayout, ReviewSide, UiFlowOpenParams,
    ViewId,
};

use super::FlowJumpTarget;
use crate::external_plugins::confirm::without_asker;

pub(super) fn flow_err_to_rpc(err: &FlowError) -> ResponseError {
    ResponseError::new(error_codes::INVALID_PARAMS, err.to_string())
}

pub(super) const fn from_proto_mode(mode: ProtoFlowViewMode) -> FlowViewMode {
    match mode {
        ProtoFlowViewMode::Step => FlowViewMode::Step,
        ProtoFlowViewMode::Map => FlowViewMode::Map,
    }
}

pub(super) const fn from_proto_style(style: ProtoFlowStyle) -> FlowStyle {
    match style {
        ProtoFlowStyle::Default => FlowStyle::Default,
        ProtoFlowStyle::Accent => FlowStyle::Accent,
        ProtoFlowStyle::Ok => FlowStyle::Ok,
        ProtoFlowStyle::Info => FlowStyle::Info,
        ProtoFlowStyle::Warn => FlowStyle::Warn,
        ProtoFlowStyle::Risk => FlowStyle::Risk,
        ProtoFlowStyle::Muted => FlowStyle::Muted,
    }
}

pub(super) const fn from_proto_layout(layout: ProtoFlowLayout) -> FlowLayout {
    match layout {
        ProtoFlowLayout::Tree => FlowLayout::Tree,
        ProtoFlowLayout::Around => FlowLayout::Around,
        ProtoFlowLayout::Columns => FlowLayout::Columns,
        ProtoFlowLayout::Stages => FlowLayout::Stages,
        ProtoFlowLayout::Modules => FlowLayout::Modules,
        ProtoFlowLayout::Grid => FlowLayout::Grid,
    }
}

pub(super) fn map_columns(columns: Vec<FlowColumn>) -> Vec<FlowColumnState> {
    let columns = columns.into_iter().map(|column| FlowColumnState {
        label: column.label,
        style: from_proto_style(column.style),
    });
    columns.collect()
}

pub(super) fn map_actions(actions: Vec<FlowMapAction>) -> Vec<FlowMapActionState> {
    let actions = actions.into_iter().map(|action| FlowMapActionState {
        id: action.id,
        label: action.label,
        hint: action.hint,
        key: action.key,
    });
    actions.collect()
}

fn from_proto_span(span: ProtoFlowSpan) -> FlowSpan {
    FlowSpan {
        text: span.text,
        style: from_proto_style(span.style),
        right: span.right,
        progress: span.progress.map(|p| FlowProgress {
            done: p.done,
            total: p.total,
        }),
    }
}

/// The two ends of each edge.
pub(super) fn map_ends(edges: Vec<FlowEdgeEnds>) -> Vec<(String, String)> {
    edges.into_iter().map(|e| (e.from, e.to)).collect()
}

pub(super) fn map_spans(spans: Vec<ProtoFlowSpan>) -> Vec<FlowSpan> {
    spans.into_iter().map(from_proto_span).collect()
}

fn from_proto_detail(detail: ProtoFlowDetail) -> FlowDetail {
    FlowDetail {
        label: detail.label,
        style: from_proto_style(detail.style),
        text: detail.text,
    }
}

fn from_proto_card(card: ProtoFlowCard) -> FlowCardState {
    FlowCardState {
        label: card.label,
        border: match card.border {
            ProtoFlowBorder::None => FlowBorder::None,
            ProtoFlowBorder::Double => FlowBorder::Double,
            ProtoFlowBorder::Rounded => FlowBorder::Rounded,
            ProtoFlowBorder::Dashed => FlowBorder::Dashed,
            ProtoFlowBorder::Square => FlowBorder::Square,
            ProtoFlowBorder::Folder => FlowBorder::Folder,
            ProtoFlowBorder::OpenFolder => FlowBorder::OpenFolder,
            ProtoFlowBorder::Heading => FlowBorder::Heading,
        },
        style: from_proto_style(card.style),
        status: card.status.map(from_proto_span),
        lines: card.lines.into_iter().map(map_spans).collect(),
        map: card.map,
        place: card.place.map(|place| FlowPlace {
            column: place.column,
            row: place.row,
        }),
        opens: card.opens,
        stage: card.stage,
        folder: card.folder,
        under: card.under,
        after: card.after,
        waits: card.waits,
        detail: card.detail.into_iter().map(from_proto_detail).collect(),
    }
}

pub(super) fn from_proto_filter_update(update: ProtoFlowFilterUpdate) -> FlowFilterUpdate {
    match update {
        ProtoFlowFilterUpdate::Keep => FlowFilterUpdate::Keep,
        ProtoFlowFilterUpdate::Clear => FlowFilterUpdate::Clear,
        ProtoFlowFilterUpdate::Set(id) => FlowFilterUpdate::Set(id),
    }
}

pub(super) fn map_filters(filters: Vec<ProtoFlowFilter>) -> Vec<FlowFilterState> {
    filters
        .into_iter()
        .map(|f| FlowFilterState {
            id: f.id,
            label: f.label,
            style: from_proto_style(f.style),
        })
        .collect()
}

pub(super) fn map_groups(groups: Vec<ProtoFlowGroup>) -> Vec<FlowGroupState> {
    groups
        .into_iter()
        .map(|g| FlowGroupState {
            label: g.label,
            count_label: g.count_label,
        })
        .collect()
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
            tags: edge.tags,
            style: from_proto_style(edge.style),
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
            lines,
            layout,
        } => Some(FlowJumpTarget::Review {
            review: ReviewId(*review),
            file: file.clone(),
            hunk: *hunk,
            lines: *lines,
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
            line,
            end_line,
            side,
            layout,
        } => FlowTarget::Review {
            review: review.0,
            file: file.map(PathBuf::from),
            hunk,
            lines: line.or(end_line).map(|_| FlowLines {
                // An end with no start is refused as lines out of order.
                first: line.unwrap_or(usize::MAX),
                last: end_line.or(line).unwrap_or_default(),
                side: match side.unwrap_or_default() {
                    ReviewSide::New => DiffSide::Proposed,
                    ReviewSide::Old => DiffSide::Base,
                },
            }),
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
                section: a.section,
            })
            .collect(),
        group: node.group,
        tags: node.tags,
        card: node.card.map(from_proto_card),
    }
}

pub(super) fn open_spec(params: UiFlowOpenParams) -> FlowOpenSpec {
    FlowOpenSpec {
        title: params.title.as_deref().map(without_asker),
        nodes: map_nodes(params.nodes),
        edges: map_edges(params.edges),
        active: params.active,
        mode: from_proto_mode(params.mode),
        filters: map_filters(params.filters),
        groups: map_groups(params.groups),
        paths: map_paths(params.paths),
        active_filter: params.active_filter,
        layout: from_proto_layout(params.layout),
        columns: map_columns(params.columns),
        stages: map_columns(params.stages),
        folders: params.folders,
        map_folders: params.map_folders,
        map_name: params.map_name,
        summary: map_spans(params.summary),
        back: params.back,
        map_actions: map_actions(params.actions),
    }
}

pub(super) fn map_paths(paths: Vec<FlowPath>) -> Vec<ToldPath> {
    let step = |step: FlowPathStep| ToldStep {
        title: step.title,
        when: step.when,
        nodes: step.nodes,
    };
    let path = |path: FlowPath| ToldPath {
        title: path.title,
        is_group: path.group,
        steps: path.steps.into_iter().map(step).collect(),
    };
    paths.into_iter().map(path).collect()
}
