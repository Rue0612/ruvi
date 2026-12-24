//! Stepping through a flow with `n` and `p`.

use super::*;

fn node(id: &str) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: id.to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: None,
    }
}

fn edge(from: &str, to: &str) -> FlowEdgeState {
    FlowEdgeState {
        from: from.to_owned(),
        to: to.to_owned(),
        label: None,
        tags: Vec::new(),
        style: FlowStyle::Default,
    }
}

#[test]
fn steps_visit_every_node_in_the_listed_order_whatever_the_links_say() {
    let mut store = FlowStore::new();
    store
        .open(
            "reviewer",
            FlowOpenSpec {
                nodes: vec![node("a"), node("b"), node("c")],
                // `a` links past `b`, and the last node links back.
                edges: vec![edge("a", "c"), edge("c", "a")],
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();
    let session = store.active_mut().unwrap();

    assert!(session.next_step());
    assert_eq!(session.active_node, "b");
    assert!(session.next_step());
    assert_eq!(session.active_node, "c");
    assert!(!session.next_step());
    assert!(!session.snapshot().has_next);
    assert!(session.prev_step());
    assert_eq!(session.active_node, "b");
    assert!(session.prev_step());
    assert_eq!(session.active_node, "a");
    assert!(!session.prev_step());
    assert!(!session.snapshot().has_prev);
}
