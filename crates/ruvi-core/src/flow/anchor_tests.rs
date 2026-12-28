//! Which node a line of code or a hunk of a review belongs to.

use std::path::{Path, PathBuf};

use super::*;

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
        lines: None,
        layout: Some(FlowReviewLayout::Inline),
    };
    let mut r_hunk = node("r_hunk", "Hunk 2", "Exact review hunk");
    r_hunk.target = FlowTarget::Review {
        review: 7,
        file: Some(PathBuf::from("src/auth.rs")),
        hunk: Some(2),
        lines: None,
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
