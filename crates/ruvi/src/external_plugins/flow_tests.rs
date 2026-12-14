//! Host wiring tests for `ui/flow` RPC handlers, jumps, anchors, inline input,
//! map click navigation, anti-spoofing, and plugin crash cleanup.

use std::path::{Path, PathBuf};

use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{
    FlowAction, FlowEdge, FlowFilter, FlowFilterUpdate, FlowId, FlowNode, FlowNodeKind, FlowStyle,
    FlowTarget, FlowViewMode, ReviewId, ReviewLayout, UiFlowActionParams, UiFlowCloseParams,
    UiFlowClosedParams, UiFlowFocusParams, UiFlowOpenParams, UiFlowUpdateParams, ViewId,
};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::{FlowJumpTarget, FlowOutgoing, PluginFlows};

fn sample_edges() -> Vec<FlowEdge> {
    vec![
        FlowEdge {
            from: "entry".into(),
            to: "rev_a".into(),
            label: Some("patch-a".into()),
            tags: Vec::new(),
            style: FlowStyle::Default,
        },
        FlowEdge {
            from: "entry".into(),
            to: "rev_b".into(),
            label: Some("patch-b".into()),
            tags: Vec::new(),
            style: FlowStyle::Default,
        },
        FlowEdge {
            from: "rev_b".into(),
            to: "summary".into(),
            label: None,
            tags: Vec::new(),
            style: FlowStyle::Default,
        },
    ]
}

fn open_params() -> UiFlowOpenParams {
    UiFlowOpenParams {
        title: Some("Auth Bug Hunt".into()),
        nodes: vec![
            FlowNode {
                id: "entry".into(),
                title: "Parse JWT".into(),
                body: "Decodes token from header.".into(),
                kind: FlowNodeKind::Explain,
                target: FlowTarget::Buffer {
                    path: "src/auth.rs".into(),
                    line: Some(10),
                    end_line: Some(18),
                },
                actions: vec![
                    FlowAction {
                        id: "reply".into(),
                        label: "Reply".into(),
                        key: Some('r'),
                        input: true,
                        placeholder: Some("Ask AI...".into()),
                    },
                    FlowAction {
                        id: "fix".into(),
                        label: "Propose Fix".into(),
                        key: Some('f'),
                        input: false,
                        placeholder: None,
                    },
                ],
                group: None,
                tags: Vec::new(),
            },
            FlowNode {
                id: "rev_a".into(),
                title: "Review Patch A".into(),
                body: "Rejects empty alg.".into(),
                kind: FlowNodeKind::Risk,
                target: FlowTarget::Review {
                    review: ReviewId(3),
                    file: Some("src/auth.rs".into()),
                    hunk: Some(0),
                    layout: Some(ReviewLayout::SideBySide),
                },
                actions: Vec::new(),
                group: None,
                tags: Vec::new(),
            },
            FlowNode {
                id: "rev_b".into(),
                title: "Review Patch B".into(),
                body: "Adds inline test.".into(),
                kind: FlowNodeKind::Tip,
                target: FlowTarget::Review {
                    review: ReviewId(4),
                    file: Some("tests/auth.rs".into()),
                    hunk: Some(1),
                    layout: Some(ReviewLayout::Inline),
                },
                actions: Vec::new(),
                group: None,
                tags: Vec::new(),
            },
            FlowNode {
                id: "summary".into(),
                title: "Summary View".into(),
                body: "See log output.".into(),
                kind: FlowNodeKind::Question,
                target: FlowTarget::View {
                    view: ViewId(9),
                    line: Some(4),
                },
                actions: Vec::new(),
                group: None,
                tags: Vec::new(),
            },
        ],
        edges: sample_edges(),
        active: Some("entry".into()),
        mode: FlowViewMode::Step,
        filters: Vec::new(),
        active_filter: None,
    }
}

#[test]
fn rpc_lifecycle_jumps_across_buffer_reviews_and_views() {
    let mut flows = PluginFlows::new();
    let (res, jump) = flows.handle_open("ai", open_params()).unwrap();
    assert_eq!(
        jump,
        Some(FlowJumpTarget::Buffer {
            path: PathBuf::from("src/auth.rs"),
            line: Some(10),
            end_line: Some(18),
        })
    );

    // Branch 2 jumps to Review 4 with inline layout.
    let out = flows.handle_key(KeyPress::char('2'));
    assert!(out.consumed && out.redraw);
    assert_eq!(
        out.jump,
        Some(FlowJumpTarget::Review {
            review: ReviewId(4),
            file: Some(PathBuf::from("tests/auth.rs")),
            hunk: Some(1),
            layout: Some(ReviewLayout::Inline),
        })
    );

    // Next step jumps to View 9.
    let out = flows.handle_key(KeyPress::char('n'));
    assert_eq!(
        out.jump,
        Some(FlowJumpTarget::View {
            view: ViewId(9),
            line: Some(4),
        })
    );

    // Focus jumps to Review 3 with side_by_side layout and switches to Map mode.
    let jump = flows
        .handle_focus(
            "ai",
            &UiFlowFocusParams {
                flow: res.flow,
                node: Some("rev_a".into()),
                mode: Some(FlowViewMode::Map),
            },
        )
        .unwrap();
    assert_eq!(
        jump,
        Some(FlowJumpTarget::Review {
            review: ReviewId(3),
            file: Some(PathBuf::from("src/auth.rs")),
            hunk: Some(0),
            layout: Some(ReviewLayout::SideBySide),
        })
    );

    // Another plugin cannot focus or close this flow.
    assert!(
        flows
            .handle_close("other", UiFlowCloseParams { flow: res.flow })
            .is_err()
    );
    flows
        .handle_close("ai", UiFlowCloseParams { flow: res.flow })
        .unwrap();
    assert!(!flows.has_open());
}

#[test]
fn inline_reply_submits_action_without_closing_and_live_updates() {
    let mut flows = PluginFlows::new();
    let (res, _) = flows.handle_open("ai", open_params()).unwrap();

    // Immediate action ('f') emits ui/flow/action with text: None.
    let out = flows.handle_key(KeyPress::char('f'));
    assert!(out.consumed);
    assert_eq!(
        flows.take_outgoing(),
        vec![FlowOutgoing::Action {
            plugin: "ai".into(),
            params: UiFlowActionParams {
                flow: res.flow,
                node: "entry".into(),
                action: "fix".into(),
                text: None,
            },
        }]
    );

    // Input action ('r') opens inline prompt; typing + Enter emits text: Some(...) and stays open.
    assert!(flows.handle_key(KeyPress::char('r')).consumed);
    assert!(flows.is_input_active());
    for ch in "check alg".chars() {
        assert!(flows.handle_key(KeyPress::char(ch)).consumed);
    }
    let enter = KeyPress::new(KeyCode::Enter, KeyModifiers::default());
    assert!(flows.handle_key(enter).consumed);
    assert!(!flows.is_input_active());
    assert!(flows.has_open());
    assert_eq!(
        flows.take_outgoing(),
        vec![FlowOutgoing::Action {
            plugin: "ai".into(),
            params: UiFlowActionParams {
                flow: res.flow,
                node: "entry".into(),
                action: "reply".into(),
                text: Some("check alg".into()),
            },
        }]
    );

    // Plugin sends live incremental ui/flow/update while flow stays open.
    let jump = flows
        .handle_update(
            "ai",
            UiFlowUpdateParams {
                flow: res.flow,
                title: None,
                nodes: None,
                edges: None,
                upsert_nodes: vec![FlowNode {
                    id: "entry".into(),
                    title: "Parse JWT (Updated)".into(),
                    body: "Confirmed alg=none bypass.".into(),
                    kind: FlowNodeKind::Risk,
                    target: FlowTarget::Buffer {
                        path: "src/auth.rs".into(),
                        line: Some(10),
                        end_line: Some(18),
                    },
                    actions: Vec::new(),
                    group: None,
                    tags: Vec::new(),
                }],
                upsert_edges: Vec::new(),
                remove_nodes: Vec::new(),
                active: None,
                mode: None,
                filters: None,
                active_filter: FlowFilterUpdate::Keep,
            },
        )
        .unwrap();
    // Active node and target didn't change, so no spurious jump!
    assert_eq!(jump, None);
    assert_eq!(
        flows.active_snapshot().unwrap().active_node.title,
        "Parse JWT (Updated)"
    );

    // Opening input again and pressing Esc cancels ONLY input without closing flow.
    flows.handle_open("ai", open_params()).unwrap();
    flows.handle_key(KeyPress::char('r'));
    assert!(flows.is_input_active());
    flows.handle_key(KeyPress::new(KeyCode::Esc, KeyModifiers::default()));
    assert!(!flows.is_input_active());
    assert!(flows.has_open());
    assert_eq!(flows.take_outgoing(), [] as [FlowOutgoing; 0]);

    // Pressing 'q' closes the topmost flow and emits ui/flow/closed.
    flows.handle_key(KeyPress::char('q'));
    let outgoing = flows.take_outgoing();
    assert_eq!(outgoing.len(), 1);
    assert!(matches!(
        outgoing[0],
        FlowOutgoing::Closed {
            ref plugin,
            params: UiFlowClosedParams { flow: FlowId(2) }
        } if plugin == "ai"
    ));
}

#[test]
fn code_as_button_anchors_and_map_click_jump_to_targets() {
    let mut flows = PluginFlows::new();
    flows.handle_open("guide", open_params()).unwrap();

    // Buffer anchors exposed for gutter/highlight rendering.
    let anchors = flows.anchors_for_buffer(Path::new("/repo/src/auth.rs"));
    assert_eq!(anchors.len(), 1);
    assert_eq!(anchors[0].node_id, "entry");

    // Clicking review hunk activates rev_b and returns its review jump target.
    let jump =
        flows.activate_at_review_hunk(ReviewId(4), Path::new("/repo/tests/auth.rs"), Some(1));
    assert_eq!(
        jump,
        Some(FlowJumpTarget::Review {
            review: ReviewId(4),
            file: Some(PathBuf::from("tests/auth.rs")),
            hunk: Some(1),
            layout: Some(ReviewLayout::Inline),
        })
    );
    assert_eq!(flows.active_snapshot().unwrap().active_node.id, "rev_b");

    // Clicking anchored buffer line switches back to entry.
    let jump = flows.activate_at_buffer_line(Path::new("/repo/src/auth.rs"), 14);
    assert_eq!(
        jump,
        Some(FlowJumpTarget::Buffer {
            path: PathBuf::from("src/auth.rs"),
            line: Some(10),
            end_line: Some(18),
        })
    );
    assert_eq!(flows.active_snapshot().unwrap().active_node.id, "entry");

    // Switch to Map mode, render, find "Review Patch A" box, and click it!
    flows.handle_key(KeyPress::char('m'));
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(100, 30);
    flows.render(&mut grid, &theme);
    let row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("Review Patch A"))
        .expect("Review Patch A rendered in map");
    let col = u16::try_from(grid.row_text(row).chars().position(|c| c == 'R').unwrap()).unwrap();
    let jump = flows.handle_map_click(100, 30, col, row);
    assert_eq!(
        jump,
        Some(FlowJumpTarget::Review {
            review: ReviewId(3),
            file: Some(PathBuf::from("src/auth.rs")),
            hunk: Some(0),
            layout: Some(ReviewLayout::SideBySide),
        })
    );
    assert_eq!(flows.active_snapshot().unwrap().active_node.id, "rev_a");
}

#[test]
fn anti_spoofing_prefix_and_plugin_crash_cleanup() {
    let mut flows = PluginFlows::new();
    flows.handle_open("plugin_a", open_params()).unwrap();
    flows.handle_open("plugin_b", open_params()).unwrap();

    let theme = UiTheme::default();
    let mut grid = CellGrid::new(100, 24);
    flows.render(&mut grid, &theme);
    let screen = (0..grid.height())
        .map(|r| grid.row_text(r))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        screen.contains("Plugin plugin_b: Auth Bug Hunt"),
        "{screen}"
    );

    assert!(flows.owners().contains("plugin_a"));
    assert!(flows.owners().contains("plugin_b"));
    assert!(flows.drop_plugin("plugin_b"));
    assert!(!flows.drop_plugin("plugin_b"));
    assert!(flows.has_open());
    assert_eq!(flows.active_snapshot().unwrap().plugin, "plugin_a");
    assert!(flows.drop_plugin("plugin_a"));
    assert!(!flows.has_open());
}

#[test]
fn map_layer_filters_cycle_with_tab_and_switch_on_pill_click() {
    let mut params = open_params();
    params.mode = FlowViewMode::Map;
    params.filters = vec![
        FlowFilter {
            id: "tier-0".into(),
            label: "Tier 0".into(),
            style: FlowStyle::Ok,
        },
        FlowFilter {
            id: "tier-2".into(),
            label: "Tier 2".into(),
            style: FlowStyle::Risk,
        },
    ];
    params.edges[0].tags = vec!["tier-2".into()];
    params.edges[0].style = FlowStyle::Risk;

    let mut flows = PluginFlows::new();
    flows.handle_open("harness", params).unwrap();
    assert_eq!(flows.active_snapshot().unwrap().active_filter, None);

    let tab = KeyPress::new(KeyCode::Tab, KeyModifiers::default());
    let back_tab = KeyPress::new(KeyCode::BackTab, KeyModifiers::default());
    assert!(flows.handle_key(tab).consumed);
    assert_eq!(
        flows.active_snapshot().unwrap().active_filter.as_deref(),
        Some("tier-0")
    );
    assert!(flows.handle_key(tab).consumed);
    assert_eq!(
        flows.active_snapshot().unwrap().active_filter.as_deref(),
        Some("tier-2")
    );
    assert!(flows.handle_key(back_tab).consumed);
    assert_eq!(
        flows.active_snapshot().unwrap().active_filter.as_deref(),
        Some("tier-0")
    );

    // Click [All] pill in the rendered filter bar to reset active_filter to None.
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(100, 30);
    flows.render(&mut grid, &theme);
    let row = (0..grid.height())
        .find(|&r| grid.row_text(r).contains("[All]"))
        .expect("[All] pill rendered");
    let col = u16::try_from(grid.row_text(row).find("[All]").unwrap() + 1).unwrap();
    assert_eq!(flows.handle_map_click(100, 30, col, row), None);
    assert_eq!(flows.active_snapshot().unwrap().active_filter, None);
}
