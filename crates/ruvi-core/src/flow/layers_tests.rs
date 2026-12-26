//! Tests for ADR 0018 interactive layered maps: `group`, `tags`, `filters`,
//! `active_filter`, dimming on the map, and validation bounds.

use super::map::{MapSizes, MapView};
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
        card: None,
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
                groups: Vec::new(),
                ..FlowOpenSpec::default()
            },
        )
        .unwrap();

    let map = MapView::default().layout(
        store.active().unwrap(),
        MapSizes {
            textwidth: 80,
            view: (100, 30),
            line_detour: 30,
        },
    );
    let dimmed = |id: &str| map.find(id).unwrap().dimmed;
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
                groups: Vec::new(),
                ..FlowOpenSpec::default()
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
