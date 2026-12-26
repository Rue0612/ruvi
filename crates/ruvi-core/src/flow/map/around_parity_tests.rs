use std::sync::Arc;

use super::*;
use crate::flow::{
    FlowCardState, FlowEdgeState, FlowNodeState, FlowOpenSpec, FlowSpan, FlowStore, FlowUpdateSpec,
};

const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: (100, 23),
    line_detour: 30,
};
const SMALL: MapSizes = MapSizes {
    textwidth: 80,
    view: (80, 19),
    line_detour: 30,
};

fn node(id: &str, border: FlowBorder) -> FlowNodeState {
    let line = vec![FlowSpan {
        text: "3 agents".to_owned(),
        style: FlowStyle::Muted,
        ..FlowSpan::default()
    }];
    FlowNodeState {
        id: id.to_owned(),
        title: format!("title of {id}"),
        body: String::new(),
        kind: crate::flow::FlowNodeKind::Explain,
        target: crate::flow::FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(FlowCardState {
            border,
            lines: vec![line.clone(), line],
            ..FlowCardState::default()
        }),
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

fn raw_session(nodes: Vec<FlowNodeState>, edges: Vec<FlowEdgeState>) -> FlowSession {
    let mut store = FlowStore::new();
    let spec = FlowOpenSpec {
        nodes: vec![node("seed", FlowBorder::Double)],
        layout: FlowLayout::Around,
        ..FlowOpenSpec::default()
    };
    let id = store.open("harness", spec).unwrap();
    let mut session = store.get(id).unwrap().clone();
    session.active_node = nodes[0].id.clone();
    session.nodes = nodes;
    session.edges = edges;
    session
}

fn deep_chain_session(count: usize) -> FlowSession {
    let mut nodes = Vec::with_capacity(count);
    let mut edges = Vec::with_capacity(count.saturating_sub(1));
    for i in 0..count {
        let border = if i == 0 {
            FlowBorder::Double
        } else {
            FlowBorder::None
        };
        nodes.push(node(&format!("n{i}"), border));
        if i > 0 {
            edges.push(edge(&format!("n{}", i - 1), &format!("n{i}")));
        }
    }
    raw_session(nodes, edges)
}

fn multi_hub_session(hubs: usize, per_hub: usize) -> FlowSession {
    let mut nodes = Vec::with_capacity(hubs * (per_hub + 1));
    let mut edges = Vec::with_capacity(hubs * per_hub);
    for h in 0..hubs {
        let hub_id = format!("h{h}");
        nodes.push(node(&hub_id, FlowBorder::Double));
        for c in 0..per_hub {
            let id = format!("{hub_id}-{c}");
            nodes.push(node(&id, FlowBorder::None));
            edges.push(edge(&hub_id, &id));
        }
    }
    raw_session(nodes, edges)
}

/// Reference implementation of the original `around` hub resolution for parity testing.
fn ref_parent_edge(session: &FlowSession, node: usize) -> Option<&FlowEdgeState> {
    let id = &session.nodes[node].id;
    session.edges.iter().find(|e| e.to == *id && e.from != *id)
}

fn ref_parent(session: &FlowSession, node: usize) -> Option<usize> {
    let found = ref_parent_edge(session, node)?;
    session.nodes.iter().position(|n| n.id == found.from)
}

fn ref_hub_of(session: &FlowSession, node: usize) -> usize {
    let mut walked = Vec::new();
    let mut at = node;
    while let Some(from) = ref_parent(session, at) {
        walked.push(at);
        if let Some(start) = walked.iter().position(|&n| n == from) {
            return walked[start..].iter().copied().min().unwrap_or(from);
        }
        at = from;
    }
    at
}

fn ref_hubs(session: &FlowSession) -> Vec<(usize, Vec<usize>)> {
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    let owners: Vec<usize> = (0..session.nodes.len())
        .map(|node| ref_hub_of(session, node))
        .collect();
    for (node, &hub) in owners.iter().enumerate() {
        if node == hub {
            out.push((hub, Vec::new()));
        }
    }
    for (node, &hub) in owners.iter().enumerate() {
        if node != hub
            && let Some((_, nodes)) = out.iter_mut().find(|(h, _)| *h == hub)
        {
            nodes.push(node);
        }
    }
    out
}

fn ref_layout(session: &FlowSession, view: &MapView, sizes: MapSizes) -> (MapLayout, bool) {
    let hubs = ref_hubs(session);
    let level = view.level.as_deref();
    let entered = level
        .filter(|_| hubs.len() > 1)
        .and_then(|id| hubs.iter().find(|(hub, _)| session.nodes[*hub].id == id));
    let mut placed: Vec<(usize, Slot)> = Vec::new();
    let mut links: Vec<(usize, usize)> = Vec::new();
    let shown: &[(usize, Vec<usize>)] = entered.map_or(&hubs[..], std::slice::from_ref);
    let slot: fn(usize) -> Slot = if shown.len() == 1 {
        around_slot
    } else {
        column_slot
    };
    for (column, (hub, nodes)) in shown.iter().enumerate() {
        let at = placed.len();
        placed.push((*hub, (column.cast_signed(), 0)));
        for (index, node) in nodes.iter().enumerate() {
            let (x, y) = slot(index);
            links.push((at, placed.len()));
            placed.push((*node, (column.cast_signed() + x, y)));
        }
    }
    let mut map = place(session, &placed, shown.len() == 1, sizes);
    let make_link = |(from, to), tree, edge: Option<&FlowEdgeState>| MapLink {
        from,
        to,
        tree,
        label: edge.and_then(|e| e.label.clone()),
        style: edge.map_or(FlowStyle::Default, |e| e.style),
        dimmed: false,
    };
    let to_hub = links.iter().map(|&(from, to)| {
        let edge = ref_parent_edge(session, placed[to].0);
        make_link((from, to), true, edge)
    });
    let card = |id: &str| {
        let node = session.nodes.iter().position(|n| n.id == id)?;
        placed.iter().position(|(n, _)| *n == node)
    };
    let others = session.edges.iter().filter_map(|edge| {
        let (from, to) = (card(&edge.from)?, card(&edge.to)?);
        let known = |&(a, b): &(usize, usize)| (a, b) == (from, to) || (a, b) == (to, from);
        let new = from != to && !links.iter().any(known);
        new.then(|| make_link((from, to), false, Some(edge)))
    });
    map.links = to_hub.chain(others).collect();
    if shown.len() > 1 {
        map.links.retain(|link| link.tree);
    }
    if let Some((hub, _)) = entered {
        map.level = Some(session.nodes[*hub].title.clone());
        let mut all_placed = Vec::new();
        for (column, (h, nodes)) in hubs.iter().enumerate() {
            all_placed.push((*h, (column.cast_signed(), 0)));
            for (index, node) in nodes.iter().enumerate() {
                let (x, y) = column_slot(index);
                all_placed.push((*node, (column.cast_signed() + x, y)));
            }
        }
        let whole = place(session, &all_placed, false, sizes);
        let there = whole.find(&session.nodes[*hub].id);
        if let Some((here, there)) = map.boxes.first().zip(there) {
            map.behind = behind(here, there, &whole);
        }
    }
    let selected = view.selected.as_deref();
    let at = [selected, Some(session.active_node.as_str())]
        .into_iter()
        .flatten()
        .find_map(|id| map.boxes.iter().position(|b| b.id == id));
    if let Some(b) = map.boxes.get_mut(at.unwrap_or(0)) {
        b.selected = true;
    }
    let goes_in = map.level.is_none()
        && hubs.len() > 1
        && map.selected().is_some_and(|b| {
            session
                .nodes
                .iter()
                .position(|n| n.id == b.id)
                .map(|i| &session.nodes[ref_hub_of(session, i)].id)
                == Some(&b.id)
        });
    map.can_enter_hub = goes_in;
    (map, goes_in)
}

#[test]
fn indexed_layout_matches_reference_across_topologies() {
    let cycle_with_tails = raw_session(
        ["n0", "n1", "n2", "n3", "n4", "n5", "n6"]
            .into_iter()
            .map(|id| node(id, FlowBorder::None))
            .collect(),
        vec![
            edge("n2", "n2"),
            edge("n3", "n1"),
            edge("n1", "n5"),
            edge("n5", "n3"),
            edge("n5", "n4"),
            edge("n4", "n6"),
            edge("n0", "n2"),
            edge("n1", "n2"),
        ],
    );
    let unknown_parent = raw_session(
        vec![node("a", FlowBorder::Double), node("b", FlowBorder::None)],
        vec![edge("missing", "b"), edge("a", "b")],
    );
    let cases = [
        ("multi_hub", multi_hub_session(4, 10)),
        ("deep_chain", deep_chain_session(40)),
        ("cycle_with_tails", cycle_with_tails),
        ("unknown_parent", unknown_parent),
    ];

    for (name, session) in cases {
        let levels = [
            None,
            Some(session.nodes[0].id.clone()),
            session.nodes.get(1).map(|n| n.id.clone()),
        ];
        for level in levels {
            for sel in [
                None,
                Some(session.nodes[0].id.clone()),
                session.nodes.last().map(|n| n.id.clone()),
            ] {
                let view = MapView {
                    selected: sel,
                    level: level.clone(),
                    ..MapView::default()
                };
                let actual = layout(&session, &view, SIZES);
                let (expected, expected_goes_in) = ref_layout(&session, &view, SIZES);
                assert_eq!(actual, expected, "{name} layout mismatch");
                assert_eq!(
                    actual.goes_in(&session),
                    expected_goes_in,
                    "{name} goes_in mismatch"
                );
            }
        }
    }
}

#[test]
fn revision_tracks_mutations_and_map_view_reuses_cached_layout() {
    let mut store = FlowStore::new();
    let spec = FlowOpenSpec {
        nodes: vec![
            node("p0", FlowBorder::Double),
            node("p0-1", FlowBorder::None),
            node("p1", FlowBorder::Double),
        ],
        edges: vec![edge("p0", "p0-1")],
        layout: FlowLayout::Around,
        ..FlowOpenSpec::default()
    };
    let flow_id = store.open("harness", spec).unwrap();
    let initial_rev = store.get(flow_id).unwrap().revision();
    let clone_before = store.get(flow_id).unwrap().clone();

    assert!(store.get_mut(flow_id).unwrap().select_node("p0-1"));
    let after_select = store.get(flow_id).unwrap().revision();
    assert!(after_select > initial_rev);
    assert!(store.get_mut(flow_id).unwrap().select_node("p0"));
    assert_eq!(store.get(flow_id).unwrap(), &clone_before);
    assert!(store.get(flow_id).unwrap().revision() > after_select);

    let view = MapView::default();
    let before = around_layout_calls();
    let first = view.layout_cached(store.get(flow_id).unwrap(), SIZES);
    let second = view.layout_cached(store.get(flow_id).unwrap(), SIZES);
    assert_eq!(around_layout_calls() - before, 1);
    assert!(Arc::ptr_eq(&first, &second));

    store
        .update(
            "harness",
            flow_id,
            FlowUpdateSpec {
                title: Some("Updated".to_owned()),
                ..FlowUpdateSpec::default()
            },
        )
        .unwrap();
    let third = view.layout_cached(store.get(flow_id).unwrap(), SIZES);
    assert_eq!(around_layout_calls() - before, 2);
    assert!(!Arc::ptr_eq(&first, &third));

    let fourth = view.layout_cached(store.get(flow_id).unwrap(), SMALL);
    assert_eq!(around_layout_calls() - before, 3);
    assert!(!Arc::ptr_eq(&third, &fourth));
}

#[test]
#[ignore = "manual performance benchmark"]
fn bench_around_layout_scaling() {
    use std::hint::black_box;
    use std::time::Instant;

    let measure = |label: &str, session: &FlowSession, iters: u32| {
        let view = MapView::default();
        let _ = black_box(layout(black_box(session), &view, SIZES));
        let start = Instant::now();
        for _ in 0..iters {
            let _ = black_box(layout(black_box(session), &view, SIZES));
        }
        let elapsed = start.elapsed();
        let per_iter_us = elapsed.as_secs_f64() * 1_000_000.0 / f64::from(iters);
        eprintln!("{label}: {per_iter_us:.2} us/iter ({iters} iters, total {elapsed:?})");
    };

    for n in [50, 100, 200] {
        let chain = deep_chain_session(n);
        measure(&format!("deep_chain_{n}"), &chain, 200);
    }
    for (hubs, per_hub) in [(5, 9), (10, 9), (20, 9)] {
        let total = hubs * (per_hub + 1);
        let multi = multi_hub_session(hubs, per_hub);
        measure(&format!("multi_hub_{total}"), &multi, 200);
    }
}
