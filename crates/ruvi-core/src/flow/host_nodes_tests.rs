//! Nodes of Ruvi's own in a plugin's flow.

use super::super::*;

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

fn store(nodes: Vec<FlowNodeState>) -> Result<FlowStore, FlowError> {
    let mut store = FlowStore::new();
    let spec = FlowOpenSpec {
        nodes,
        ..FlowOpenSpec::default()
    };
    store.open("agent", spec).map(|_| store)
}

/// They come after the plugin's, are replaced as a whole, and leave the
/// selection on a node that exists.
#[test]
fn host_nodes_follow_the_plugins_and_are_replaced() {
    let mut store = store(vec![node("a")]).unwrap();
    let session = store.active_mut().unwrap();
    let ids = |s: &FlowSession| s.nodes.iter().map(|n| n.id.clone()).collect::<Vec<_>>();
    assert!(session.set_host_nodes(vec![node("ruvi:0"), node("ruvi:1")]));
    assert!(!session.set_host_nodes(vec![node("ruvi:0"), node("ruvi:1")]));
    assert_eq!(ids(session), ["a", "ruvi:0", "ruvi:1"]);
    assert!(session.select_node("ruvi:1"));
    assert!(session.set_host_nodes(vec![node("ruvi:0")]));
    assert_eq!(ids(session), ["a", "ruvi:0"]);
    assert_eq!(session.active_node, "a");
}

/// A plugin can't pass its own node off as one of Ruvi's.
#[test]
fn a_plugin_cannot_use_a_reserved_id() {
    assert!(store(vec![node("ruvi:0")]).is_err());
    assert!(store(vec![node("a"), node("ruvi:x")]).is_err());
}

/// A map of Ruvi's own doesn't say "Plugin" and has no steps to follow. No
/// plugin can own one: their names hold no colon.
#[test]
fn ruvis_own_map_is_not_a_plugins() {
    let has_steps = |owner: &str| {
        let mut store = FlowStore::new();
        let spec = FlowOpenSpec {
            nodes: vec![node("a")],
            ..FlowOpenSpec::default()
        };
        store.open(owner, spec).unwrap();
        has_steps(&store.sessions()[0])
    };
    assert_eq!(format_flow_title("agent", "Map"), "Plugin agent: Map");
    assert!(has_steps("agent"));
    assert_eq!(format_flow_title(HOST_OWNER, "Map"), "Map");
    assert!(!has_steps(HOST_OWNER));
}

/// A flow always keeps a node of its plugin, so there is one to be on when
/// Ruvi's go.
#[test]
fn a_plugin_cannot_leave_only_ruvis_nodes() {
    let mut store = store(vec![node("a"), node("b")]).unwrap();
    let session = store.active_mut().unwrap();
    let id = session.id;
    assert!(session.set_host_nodes(vec![node("ruvi:0")]));
    let remove = |ids: &[&str]| FlowUpdateSpec {
        remove_nodes: ids.iter().map(|id| (*id).to_owned()).collect(),
        ..FlowUpdateSpec::default()
    };
    let refused = store.update("agent", id, remove(&["a", "b"]));
    assert_eq!(refused, Err(FlowError::EmptyNodes));
    store.update("agent", id, remove(&["a"])).unwrap();
    let session = store.active_mut().unwrap();
    assert!(session.set_host_nodes(Vec::new()));
    assert_eq!(session.active_node, "b");
}
