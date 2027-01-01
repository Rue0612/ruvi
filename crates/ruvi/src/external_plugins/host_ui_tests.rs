//! The plugin UI state next to the editor: which calls it serves, flow
//! anchors that follow the cursor, and cleanup when a plugin stops.

use std::collections::BTreeSet;
use std::fs;

use ruvi_core::coords::CharIdx;
use ruvi_core::editor::EditorState;
use ruvi_protocols::plugin::{
    FlowNode, FlowNodeKind, FlowTarget, FlowViewMode, ReviewFileChange, ReviewLayout,
    ReviewProposeParams, UiFlowOpenParams, methods,
};
use tempfile::tempdir;

use super::*;

fn anchored_flow(path: &str) -> UiFlowOpenParams {
    let node = |id: &str, line: usize| FlowNode {
        id: id.into(),
        title: id.into(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::Buffer {
            path: path.into(),
            line: Some(line),
            end_line: Some(line),
        },
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: None,
    };
    UiFlowOpenParams {
        title: Some("Tour".into()),
        nodes: vec![node("first", 0), node("third", 2)],
        edges: Vec::new(),
        active: Some("first".into()),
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
fn serves_the_v1_methods_that_keep_state() {
    for method in [
        methods::UI_CONFIRM,
        methods::UI_FLOW_OPEN,
        methods::UI_FLOW_UPDATE,
        methods::UI_FLOW_FOCUS,
        methods::UI_FLOW_CLOSE,
        methods::REVIEW_PROPOSE,
        methods::REVIEW_FOCUS,
        methods::TAB_OPEN,
        methods::TAB_FOCUS,
        methods::EDITOR_OPEN,
    ] {
        assert!(handles(method), "{method}");
    }
    assert!(!handles(methods::EDITOR_TEXT));
    assert!(!handles(methods::UI_OPEN));
}

#[test]
fn cursor_on_an_anchored_line_activates_its_node() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.rs");
    fs::write(&path, "one\ntwo\nthree\n").unwrap();
    let mut editor = EditorState::new();
    editor.open_file(&path).unwrap();
    let mut ui = PluginUi::default();
    ui.flows
        .handle_open("guide", anchored_flow(&path.display().to_string()))
        .unwrap();

    // Line 0 is already the active node.
    assert!(!ui.follow_cursor(&editor));
    // Moving to line 2 activates the node anchored there, once.
    editor.set_cursor(CharIdx("one\ntwo\n".len()));
    assert!(ui.follow_cursor(&editor));
    assert_eq!(ui.flows.active_snapshot().unwrap().active_node.id, "third");
    assert!(!ui.follow_cursor(&editor));
}

#[test]
fn a_stopped_plugin_loses_its_flows_and_reviews() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("a.rs");
    fs::write(&path, "one\n").unwrap();
    let mut editor = EditorState::new();
    let mut ui = PluginUi::default();
    ui.flows.handle_open("gone", anchored_flow("a.rs")).unwrap();
    ui.flows
        .handle_open("alive", anchored_flow("a.rs"))
        .unwrap();
    let review = ReviewProposeParams {
        title: None,
        description: None,
        layout: ReviewLayout::Inline,
        changes: vec![ReviewFileChange {
            path: Some(path.display().to_string()),
            buffer: None,
            version: None,
            delete: false,
            edits: Vec::new(),
            base: None,
        }],
        pull_request: None,
        list: None,
    };
    ui.reviews
        .propose(
            "gone",
            &review,
            &mut editor,
            &[Root::at_real(dir.path().to_path_buf())],
        )
        .unwrap();
    assert!(ui.flows.has_open());
    assert_eq!(
        ui.owners(),
        BTreeSet::from(["alive".to_owned(), "gone".to_owned()])
    );

    let running = BTreeSet::from(["alive".to_owned()]);
    assert!(ui.retain_running(&mut editor, &running));
    assert_eq!(ui.owners(), BTreeSet::from(["alive".to_owned()]));
    // Nothing more to forget the second time.
    assert!(!ui.retain_running(&mut editor, &running));
    // A stopped plugin gets no notification.
    assert!(ui.take_notices().is_empty());
}
