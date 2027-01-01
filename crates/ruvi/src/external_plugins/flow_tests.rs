//! Host wiring tests for `ui/flow` RPC handlers, jumps, anchors, inline input,
//! map click navigation, anti-spoofing, and plugin crash cleanup.

use std::path::{Path, PathBuf};

use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{
    FlowAction, FlowEdge, FlowFilterUpdate, FlowId, FlowNode, FlowNodeKind, FlowStyle, FlowTarget,
    FlowViewMode, ReviewId, ReviewLayout, UiFlowActionParams, UiFlowCloseParams,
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

fn entry_actions() -> Vec<FlowAction> {
    vec![
        FlowAction {
            id: "reply".into(),
            label: "Reply".into(),
            key: Some('r'),
            input: true,
            placeholder: Some("Ask AI...".into()),
            section: None,
        },
        FlowAction {
            id: "fix".into(),
            label: "Propose Fix".into(),
            key: Some('f'),
            input: false,
            placeholder: None,
            section: None,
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
                actions: entry_actions(),
                group: None,
                tags: Vec::new(),
                card: None,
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
                    line: None,
                    end_line: None,
                    side: None,
                    layout: Some(ReviewLayout::SideBySide),
                },
                actions: Vec::new(),
                group: None,
                tags: Vec::new(),
                card: None,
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
                    line: None,
                    end_line: None,
                    side: None,
                    layout: Some(ReviewLayout::Inline),
                },
                actions: Vec::new(),
                group: None,
                tags: Vec::new(),
                card: None,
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
                card: None,
            },
        ],
        edges: sample_edges(),
        active: Some("entry".into()),
        mode: FlowViewMode::Step,
        filters: Vec::new(),
        active_filter: None,
        groups: Vec::new(),
        columns: Vec::new(),
        stages: Vec::new(),
        folders: Vec::new(),
        map_folders: Vec::new(),
        paths: Vec::new(),
        map_name: None,
        layout: ruvi_protocols::plugin::FlowLayout::default(),
        summary: Vec::new(),
        back: false,
        actions: Vec::new(),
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
            lines: None,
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
            lines: None,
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
                node: Some("entry".into()),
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
                node: Some("entry".into()),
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
                    card: None,
                }],
                upsert_edges: Vec::new(),
                remove_edges: Vec::new(),
                remove_nodes: Vec::new(),
                active: None,
                mode: None,
                filters: None,
                active_filter: FlowFilterUpdate::Keep,
                groups: None,
                columns: None,
                stages: None,
                folders: None,
                map_folders: None,
                paths: None,
                actions: None,
                summary: None,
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
fn code_as_button_anchors_jump_to_targets() {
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
            lines: None,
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
}

/// Ruvi says who shows a flow, never the title of a plugin.
#[test]
fn a_title_cannot_name_another_plugin() {
    let mut flows = PluginFlows::new();
    let mut params = open_params();
    params.title = Some("Plugin ruvi-harness: Walkthrough".to_owned());
    flows.handle_open("plugin_a", params).unwrap();
    let mut grid = CellGrid::new(100, 24);
    flows.render(&mut grid, &UiTheme::default());
    let rows: Vec<_> = (0..grid.height()).map(|r| grid.row_text(r)).collect();
    let screen = rows.join("\n");
    assert!(screen.contains("Walkthrough"), "{screen}");
    assert!(screen.contains("Plugin plugin_a"), "{screen}");
    assert!(!screen.contains("ruvi-harness"), "{screen}");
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
    for part in ["Auth Bug Hunt", "Plugin plugin_b"] {
        assert!(screen.contains(part), "{screen}");
    }

    assert!(flows.owners().contains("plugin_a"));
    assert!(flows.owners().contains("plugin_b"));
    assert!(flows.drop_plugin("plugin_b"));
    assert!(!flows.drop_plugin("plugin_b"));
    assert!(flows.has_open());
    assert_eq!(flows.active_snapshot().unwrap().plugin, "plugin_a");
    assert!(flows.drop_plugin("plugin_a"));
    assert!(!flows.has_open());
}
