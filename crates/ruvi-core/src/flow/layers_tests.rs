//! Tests for ADR 0018 interactive layered maps: `group`, `tags`, `filters`,
//! `active_filter`, focus-neighborhood dimming, and validation bounds.

use super::*;

fn tagged_node(id: &str, title: &str, group: Option<&str>, tags: &[&str]) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: title.to_owned(),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: group.map(str::to_owned),
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
    }
}

fn tagged_edge(from: &str, to: &str, tags: &[&str], style: FlowStyle) -> FlowEdgeState {
    FlowEdgeState {
        from: from.to_owned(),
        to: to.to_owned(),
        label: Some(format!("{from}->{to}")),
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        style,
    }
}

fn filter(id: &str, label: &str, style: FlowStyle) -> FlowFilterState {
    FlowFilterState {
        id: id.to_owned(),
        label: label.to_owned(),
        style,
    }
}

#[test]
fn focus_neighborhood_dims_unrelated_nodes_and_edges_when_all_is_active() {
    let mut store = FlowStore::new();
    store
        .open(
            "harness",
            FlowOpenSpec {
                title: Some("Three Zones".into()),
                nodes: vec![
                    tagged_node("cfg", "Config", Some("Host"), &[]),
                    tagged_node("core", "Ruvi Core", Some("Host"), &["tier-2"]),
                    tagged_node(
                        "policy",
                        "Console Policy",
                        Some("Zone B"),
                        &["tier-0", "tier-2"],
                    ),
                    tagged_node("graph", "Code Graph", Some("Zone B"), &["tier-0"]),
                    tagged_node("cmd", "Offline Sandbox", Some("Zone C"), &["tier-1"]),
                ],
                edges: vec![
                    tagged_edge("cfg", "core", &[], FlowStyle::Default),
                    tagged_edge("policy", "core", &["tier-2"], FlowStyle::Risk),
                    tagged_edge("policy", "graph", &["tier-0"], FlowStyle::Ok),
                    tagged_edge("policy", "cmd", &["tier-1"], FlowStyle::Info),
                ],
                active: Some("core".into()),
                mode: FlowViewMode::Map,
                filters: vec![
                    filter("tier-0", "Tier 0", FlowStyle::Ok),
                    filter("tier-1", "Tier 1", FlowStyle::Info),
                    filter("tier-2", "Tier 2", FlowStyle::Risk),
                ],
                active_filter: None,
            },
        )
        .unwrap();

    let snap = store.active_snapshot().unwrap();
    let dimmed = |id: &str| snap.map.boxes.iter().find(|b| b.id == id).unwrap().dimmed;
    // Direct neighborhood of `core` is {core, cfg, policy}; graph and cmd are dimmed.
    assert!(!dimmed("core"));
    assert!(!dimmed("cfg"));
    assert!(!dimmed("policy"));
    assert!(dimmed("graph"));
    assert!(dimmed("cmd"));

    let edge_state = |from: &str, to: &str| {
        let e = snap
            .map
            .edges
            .iter()
            .find(|e| e.from == from && e.to == to)
            .unwrap();
        (e.highlighted, e.dimmed)
    };
    assert_eq!(edge_state("cfg", "core"), (true, false));
    assert_eq!(edge_state("policy", "core"), (true, false));
    assert_eq!(edge_state("policy", "graph"), (false, true));
    assert_eq!(edge_state("policy", "cmd"), (false, true));
}

#[test]
fn layer_filter_highlights_matching_path_and_cycles_cleanly() {
    let mut store = FlowStore::new();
    store
        .open(
            "harness",
            FlowOpenSpec {
                title: Some("Layers".into()),
                nodes: vec![
                    tagged_node("agent", "Zone A Agent", Some("Zone A"), &[]),
                    tagged_node("policy", "Policy", Some("Zone B"), &["tier-0"]),
                    tagged_node("graph", "Code Graph", Some("Zone B"), &["tier-0"]),
                    tagged_node("cmd", "Console", Some("Zone C"), &["tier-1"]),
                ],
                edges: vec![
                    tagged_edge("agent", "policy", &["tier-0"], FlowStyle::Ok),
                    tagged_edge("policy", "graph", &["tier-0"], FlowStyle::Ok),
                    tagged_edge("policy", "cmd", &["tier-1"], FlowStyle::Info),
                ],
                active: Some("agent".into()),
                mode: FlowViewMode::Map,
                filters: vec![
                    filter("tier-0", "Tier 0", FlowStyle::Ok),
                    filter("tier-1", "Tier 1", FlowStyle::Info),
                ],
                active_filter: Some("tier-0".into()),
            },
        )
        .unwrap();

    let snap = store.active_snapshot().unwrap();
    let dimmed = |id: &str| snap.map.boxes.iter().find(|b| b.id == id).unwrap().dimmed;
    // `agent` is highlighted because a `tier-0` edge connects it to `policy`.
    assert!(!dimmed("agent"));
    assert!(!dimmed("policy"));
    assert!(!dimmed("graph"));
    assert!(dimmed("cmd"));

    let session = store.active_mut().unwrap();
    assert!(session.cycle_filter_next());
    assert_eq!(session.active_filter.as_deref(), Some("tier-1"));
    assert!(session.cycle_filter_next());
    assert_eq!(session.active_filter, None);
    assert!(session.cycle_filter_prev());
    assert_eq!(session.active_filter.as_deref(), Some("tier-1"));
    assert!(session.set_filter(None));
    assert_eq!(session.active_filter, None);
}

#[test]
fn update_validates_filters_and_resets_removed_active_filter() {
    let mut store = FlowStore::new();
    let id = store
        .open(
            "harness",
            FlowOpenSpec {
                title: Some("Patch".into()),
                nodes: vec![tagged_node("a", "A", Some("G"), &["t1"])],
                edges: Vec::new(),
                active: None,
                mode: FlowViewMode::Map,
                filters: vec![filter("t1", "T1", FlowStyle::Info)],
                active_filter: Some("t1".into()),
            },
        )
        .unwrap();

    // Unknown filter is rejected atomically.
    let err = store
        .update(
            "harness",
            id,
            FlowUpdateSpec {
                active_filter: FlowFilterUpdate::Set("missing".into()),
                ..FlowUpdateSpec::default()
            },
        )
        .unwrap_err();
    assert_eq!(err, FlowError::UnknownFilter("missing".into()));

    // Replacing filters without `t1` resets active_filter to None.
    store
        .update(
            "harness",
            id,
            FlowUpdateSpec {
                filters: Some(vec![filter("t2", "T2", FlowStyle::Warn)]),
                ..FlowUpdateSpec::default()
            },
        )
        .unwrap();
    assert_eq!(store.active().unwrap().active_filter, None);

    // Explicit Set("t2") activates, Clear resets back to All.
    store
        .update(
            "harness",
            id,
            FlowUpdateSpec {
                active_filter: FlowFilterUpdate::Set("t2".into()),
                ..FlowUpdateSpec::default()
            },
        )
        .unwrap();
    assert_eq!(store.active().unwrap().active_filter.as_deref(), Some("t2"));
    store
        .update(
            "harness",
            id,
            FlowUpdateSpec {
                active_filter: FlowFilterUpdate::Clear,
                ..FlowUpdateSpec::default()
            },
        )
        .unwrap();
    assert_eq!(store.active().unwrap().active_filter, None);
}
