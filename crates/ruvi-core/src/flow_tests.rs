//! Unit tests for the frontend-agnostic `ui/flow` overlay engine.

use std::path::{Path, PathBuf};

use super::map::{MapSizes, MapView};
use super::*;

/// Sizes for map layouts in these tests.
const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: (100, 30),
    line_detour: 30,
};

fn node(id: &str, title: &str, body: &str) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: None,
    }
}

fn edge(from: &str, to: &str, label: Option<&str>) -> FlowEdgeState {
    FlowEdgeState {
        from: from.to_owned(),
        to: to.to_owned(),
        label: label.map(str::to_owned),
        tags: Vec::new(),
        style: FlowStyle::Default,
    }
}

fn action(id: &str, label: &str, key: Option<char>, input: bool) -> FlowActionState {
    FlowActionState {
        id: id.to_owned(),
        label: label.to_owned(),
        key,
        input,
        placeholder: input.then(|| "Ask a question...".to_owned()),
        section: None,
    }
}

#[test]
fn linear_tutorial_steps_forward_and_backward() {
    let mut store = FlowStore::new();
    let id = store
        .open(
            "tutor",
            FlowOpenSpec {
                title: Some("Ownership Basics".to_owned()),
                nodes: vec![
                    node("n1", "Move", "Values move by default."),
                    node("n2", "Borrow", "References borrow without moving."),
                    node("n3", "Drop", "Values drop at scope end."),
                ],
                edges: vec![edge("n1", "n2", None), edge("n2", "n3", None)],
                active: None,
                mode: FlowViewMode::Step,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();

    assert_eq!(store.len(), 1);
    let snap = store.active_snapshot().unwrap();
    assert_eq!(snap.id, id);
    assert_eq!(snap.active_node.id, "n1");
    assert!(!snap.has_prev);
    assert!(snap.has_next);

    let session = store.active_mut().unwrap();
    assert!(!session.prev_step());
    assert!(session.next_step());
    assert_eq!(session.active_node, "n2");
    assert!(session.next_step());
    assert_eq!(session.active_node, "n3");
    assert!(!session.next_step());
    assert!(session.prev_step());
    assert_eq!(session.active_node, "n2");
    assert!(session.prev_step());
    assert_eq!(session.active_node, "n1");
}

#[test]
fn branching_flow_navigation_map_layout_and_hit_test() {
    let mut store = FlowStore::new();
    let mut risk = node("err", "Auth Bypass", "Missing signature check.");
    risk.kind = FlowNodeKind::Risk;
    let mut question = node("ok", "Valid Token", "Proceeds to handler.");
    question.kind = FlowNodeKind::Question;
    store
        .open(
            "reviewer",
            FlowOpenSpec {
                title: Some("Auth Trace".to_owned()),
                nodes: vec![
                    node("entry", "Verify Request", "Incoming HTTP request."),
                    risk,
                    question,
                    node("done", "Audit Log", "Logs outcome."),
                ],
                edges: vec![
                    edge("entry", "err", Some("invalid")),
                    edge("entry", "ok", Some("valid")),
                    edge("err", "done", None),
                    edge("ok", "done", None),
                ],
                active: Some("entry".to_owned()),
                mode: FlowViewMode::Step,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();

    let session = store.active_mut().unwrap();
    let layout = MapView::default().layout(session, SIZES);
    assert_eq!(layout.boxes.len(), 4);
    // Three tree links (entry to err and ok, err to done) and `ok -> done`
    // drawn over the tree.
    assert_eq!(layout.links.iter().filter(|l| l.tree).count(), 3);
    assert_eq!(layout.links.iter().filter(|l| !l.tree).count(), 1);

    // Left to right: entry, then err above ok in one column, then done.
    let by_id = |id: &str| layout.find(id).unwrap();
    assert_eq!(by_id("entry").x, 0);
    assert_eq!(by_id("err").x, by_id("ok").x);
    assert!(by_id("err").x > by_id("entry").x);
    assert!(by_id("err").y < by_id("ok").y);
    assert!(by_id("done").x > by_id("ok").x);
    assert!(by_id("entry").selected);
    assert!(!by_id("err").selected);

    // Hit-test lands inside each box and returns None in gaps.
    let ok_box = by_id("ok");
    assert_eq!(layout.hit_test(ok_box.x, ok_box.y), Some("ok"));
    assert_eq!(
        layout.hit_test(ok_box.x + ok_box.width - 1, ok_box.y + ok_box.height - 1),
        Some("ok")
    );
    assert_eq!(layout.hit_test(ok_box.x.saturating_sub(1), ok_box.y), None);

    // Branch selection follows outgoing edge index.
    assert!(session.follow_branch(1));
    assert_eq!(session.active_node, "ok");
    assert!(!session.follow_branch(5));
    assert!(session.next_step());
    assert_eq!(session.active_node, "done");
}

#[test]
fn cyclic_graph_layouts_deterministically_without_hanging() {
    let mut store = FlowStore::new();
    store
        .open(
            "cycles",
            FlowOpenSpec {
                title: Some("Loop".to_owned()),
                nodes: vec![node("a", "Step A", ""), node("b", "Step B", "")],
                edges: vec![edge("a", "b", Some("next")), edge("b", "a", Some("retry"))],
                active: None,
                mode: FlowViewMode::Map,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();
    let layout = MapView::default().layout(store.active().unwrap(), SIZES);
    assert_eq!(layout.boxes.len(), 2);
    // `a -> b` is the tree link; `b -> a` would close a loop, so it is the
    // same pair drawn once.
    assert_eq!(layout.links.len(), 1);
    assert!(layout.width > 0 && layout.height > 0);
}

#[test]
fn incremental_update_preserves_active_node_and_mode() {
    let mut store = FlowStore::new();
    let id = store
        .open(
            "ai",
            FlowOpenSpec {
                title: Some("Live Trace".to_owned()),
                nodes: vec![
                    node("n1", "Init", "Initial step"),
                    node("n2", "Check", "Second step"),
                ],
                edges: vec![edge("n1", "n2", Some("go"))],
                active: Some("n2".to_owned()),
                mode: FlowViewMode::Map,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();

    // Upsert a new node, update an existing node, upsert edge, remove n1.
    store
        .update(
            "ai",
            id,
            FlowUpdateSpec {
                upsert_nodes: vec![
                    node("n2", "Check v2", "Updated body"),
                    node("n3", "Fix", "Proposed fix"),
                ],
                upsert_edges: vec![edge("n2", "n3", Some("apply"))],
                remove_nodes: vec!["n1".to_owned()],
                ..FlowUpdateSpec::default()
            },
        )
        .unwrap();

    let s = store.get(id).unwrap();
    assert_eq!(s.active_node, "n2");
    assert_eq!(s.mode, FlowViewMode::Map);
    assert_eq!(s.nodes.len(), 2);
    assert_eq!(s.active().unwrap().title, "Check v2");
    // Incident edge n1 -> n2 was dropped; n2 -> n3 remains.
    assert_eq!(s.edges, vec![edge("n2", "n3", Some("apply"))]);

    // Removing the active node falls back to first remaining node cleanly.
    store
        .update(
            "ai",
            id,
            FlowUpdateSpec {
                remove_nodes: vec!["n2".to_owned()],
                ..FlowUpdateSpec::default()
            },
        )
        .unwrap();
    assert_eq!(store.get(id).unwrap().active_node, "n3");

    // Failed update is atomic and does not corrupt the open session.
    let err = store.update(
        "ai",
        id,
        FlowUpdateSpec {
            remove_nodes: vec!["n3".to_owned()],
            ..FlowUpdateSpec::default()
        },
    );
    assert_eq!(err, Err(FlowError::EmptyNodes));
    assert_eq!(store.get(id).unwrap().nodes.len(), 1);
}

#[test]
fn code_anchors_match_buffer_lines_and_review_hunks() {
    let mut store = FlowStore::new();
    let mut n1 = node("n1", "Parser", "Line range anchor");
    n1.kind = FlowNodeKind::Explain;
    n1.target = FlowTarget::Buffer {
        path: PathBuf::from("src/parser.rs"),
        line: Some(10),
        end_line: Some(15),
    };
    let mut n2 = node("n2", "Risky", "Single line anchor");
    n2.kind = FlowNodeKind::Risk;
    n2.target = FlowTarget::Buffer {
        path: PathBuf::from("./src/parser.rs"),
        line: Some(25),
        end_line: None,
    };
    let mut r_file = node("r_file", "File note", "Review file fallback");
    r_file.target = FlowTarget::Review {
        review: 7,
        file: Some(PathBuf::from("src/auth.rs")),
        hunk: None,
        layout: Some(FlowReviewLayout::Inline),
    };
    let mut r_hunk = node("r_hunk", "Hunk 2", "Exact review hunk");
    r_hunk.target = FlowTarget::Review {
        review: 7,
        file: Some(PathBuf::from("src/auth.rs")),
        hunk: Some(2),
        layout: Some(FlowReviewLayout::SideBySide),
    };
    store
        .open(
            "guide",
            FlowOpenSpec {
                title: Some("Anchors".to_owned()),
                nodes: vec![n1, n2, r_file, r_hunk],
                edges: Vec::new(),
                active: None,
                mode: FlowViewMode::Step,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();

    // Buffer anchors match both relative and absolute paths cleanly.
    let anchors = store.anchors_for_buffer(Path::new("/repo/src/parser.rs"));
    assert_eq!(anchors.len(), 2);
    assert_eq!(anchors[0].node_id, "n1");
    assert_eq!((anchors[0].start_line, anchors[0].end_line), (10, 15));
    assert!(anchors[0].active);
    assert_eq!(anchors[1].node_id, "n2");
    assert_eq!((anchors[1].start_line, anchors[1].end_line), (25, 25));
    assert!(!anchors[1].active);

    assert_eq!(
        store.node_at_buffer_line(Path::new("/repo/src/parser.rs"), 12),
        Some("n1")
    );
    assert_eq!(
        store.node_at_buffer_line(Path::new("src/parser.rs"), 25),
        Some("n2")
    );
    assert_eq!(
        store.node_at_buffer_line(Path::new("src/parser.rs"), 20),
        None
    );

    // Review hunk specificity: exact file+hunk beats file-only fallback.
    assert_eq!(
        store.node_at_review_hunk(7, Path::new("/repo/src/auth.rs"), Some(2)),
        Some("r_hunk")
    );
    assert_eq!(
        store.node_at_review_hunk(7, Path::new("src/auth.rs"), Some(0)),
        Some("r_file")
    );
    assert_eq!(
        store.node_at_review_hunk(99, Path::new("src/auth.rs"), Some(2)),
        None
    );
}

#[test]
fn inline_reply_input_and_immediate_actions() {
    let mut store = FlowStore::new();
    let mut n = node("n1", "Question", "Should we cache this?");
    n.kind = FlowNodeKind::Question;
    n.actions = vec![
        action("reply", "Reply", Some('r'), true),
        action("apply", "Apply Fix", Some('a'), false),
    ];
    let flow_id = store
        .open(
            "assistant",
            FlowOpenSpec {
                title: Some("Q&A".to_owned()),
                nodes: vec![n],
                edges: Vec::new(),
                active: None,
                mode: FlowViewMode::Step,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();

    let session = store.active_mut().unwrap();
    // Immediate action emits right away with text: None.
    let immediate = session.trigger_action_key('a').unwrap();
    assert_eq!(
        immediate,
        FlowActionEvent {
            flow: flow_id,
            plugin: "assistant".to_owned(),
            node: "n1".to_owned(),
            action: "apply".to_owned(),
            text: None,
        }
    );
    assert!(session.input.is_none());

    // Input action opens inline prompt without emitting yet.
    assert!(session.trigger_action_key('r').is_none());
    assert!(session.input.is_some());
    for ch in ['Y', 'e', 's', '!'] {
        assert!(session.input_insert_char(ch));
    }
    assert!(session.input_backspace());
    assert!(session.input_move_left());
    assert!(session.input_insert_char('p'));
    assert!(session.input_move_right());
    assert!(!session.input_insert_char('\x1b')); // control char ignored

    // Submitting emits event with text and closes ONLY input; flow stays open.
    let submitted = session.input_submit().unwrap();
    assert_eq!(submitted.action, "reply");
    assert_eq!(submitted.text.as_deref(), Some("Yeps"));
    assert!(session.input.is_none());
    assert!(!store.is_empty());

    // Opening and cancelling input leaves flow open without emitting.
    let session = store.active_mut().unwrap();
    assert!(session.trigger_action("reply").is_none());
    assert!(session.input_cancel());
    assert!(session.input.is_none());
    assert!(!store.is_empty());
}

#[test]
fn anti_spoofing_sanitization_bounds_and_ownership_cleanup() {
    let mut store = FlowStore::new();
    let mut dirty = node("n\x1b1", "Bad\x1b[31mTitle", "Line1\r\nLine2\x07\tEnd");
    dirty.actions = vec![action("a1", "Go\nNow", Some('g'), false)];
    let id = store
        .open(
            "rogue",
            FlowOpenSpec {
                title: Some("Plugin trusted: Fake\x1b[2J".to_owned()),
                nodes: vec![dirty],
                edges: Vec::new(),
                active: None,
                mode: FlowViewMode::Step,
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();

    let snap = store.active_snapshot().unwrap();
    // Always prefixed with actual owner plugin name and stripped of control chars.
    assert_eq!(
        snap.display_title(),
        "Plugin rogue: Plugin trusted: Fake[2J"
    );
    assert!(!snap.display_title().contains('\x1b'));
    assert_eq!(snap.active_node.id, "n1");
    assert_eq!(snap.active_node.title, "Bad[31mTitle");
    assert_eq!(snap.active_node.body, "Line1\nLine2 End");

    // Ownership isolation: another plugin cannot mutate, focus, or close.
    assert_eq!(
        store.update("other", id, FlowUpdateSpec::default()),
        Err(FlowError::NotFound(id))
    );
    assert_eq!(
        store.focus("other", id, None, None),
        Err(FlowError::NotFound(id))
    );
    assert_eq!(store.close("other", id), Err(FlowError::NotFound(id)));

    // Bounds validation checks.
    assert_eq!(
        store.open("p", FlowOpenSpec::default()),
        Err(FlowError::EmptyNodes)
    );
    let dup = FlowOpenSpec {
        nodes: vec![node("x", "A", ""), node("x", "B", "")],
        ..FlowOpenSpec::default()
    };
    assert_eq!(store.open("p", dup), Err(FlowError::InvalidId("x".into())));

    let too_many_nodes = FlowOpenSpec {
        nodes: (0..=MAX_FLOW_NODES)
            .map(|i| node(&format!("n{i}"), "T", ""))
            .collect(),
        ..FlowOpenSpec::default()
    };
    assert_eq!(
        store.open("p", too_many_nodes),
        Err(FlowError::TooManyNodes(MAX_FLOW_NODES))
    );

    let long_title = FlowOpenSpec {
        nodes: vec![node("n", &"a".repeat(MAX_NODE_TITLE_CHARS + 1), "")],
        ..FlowOpenSpec::default()
    };
    assert!(matches!(
        store.open("p", long_title),
        Err(FlowError::TextTooLong {
            field: "node.title",
            ..
        })
    ));

    let too_many_actions = FlowOpenSpec {
        nodes: vec![FlowNodeState {
            actions: (0..=MAX_FLOW_ACTIONS)
                .map(|i| action(&format!("a{i}"), "L", None, false))
                .collect(),
            ..node("n", "T", "")
        }],
        ..FlowOpenSpec::default()
    };
    let too_many = FlowError::TooManyActions("n".into(), MAX_FLOW_ACTIONS);
    assert_eq!(store.open("p", too_many_actions), Err(too_many));

    // Plugin crash cleanup drops all flows of that plugin only.
    let other_id = store
        .open(
            "keeper",
            FlowOpenSpec {
                nodes: vec![node("k1", "Keep", "")],
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();
    assert_eq!(store.drop_plugin("rogue"), 1);
    assert!(store.get(id).is_none());
    assert!(store.get(other_id).is_some());
}
