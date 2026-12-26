use super::*;
use crate::flow::map::MapDirection;
use crate::flow::{
    FlowCardState, FlowEdgeState, FlowNodeState, FlowOpenSpec, FlowSpan, FlowStore, FlowViewMode,
};

/// The map's part of a 100x28 terminal.
const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: (100, 23),
    line_detour: 30,
};
/// The map's part of an 80x24 terminal.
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

/// One flow with a hub for each entry of `agents`, holding that many nodes
/// named `p<hub>-<n>`.
fn store(agents: &[usize]) -> FlowStore {
    let mut spec = FlowOpenSpec {
        layout: FlowLayout::Around,
        ..FlowOpenSpec::default()
    };
    for (hub, count) in agents.iter().enumerate() {
        let hub = format!("p{hub}");
        spec.nodes.push(node(&hub, FlowBorder::Double));
        for n in 0..*count {
            let id = format!("{hub}-{n}");
            spec.nodes.push(node(&id, FlowBorder::None));
            spec.edges.push(FlowEdgeState {
                from: hub.clone(),
                to: id,
                label: None,
                tags: Vec::new(),
                style: FlowStyle::Default,
            });
        }
    }
    let mut store = FlowStore::new();
    store.open("harness", spec).unwrap();
    store
}

fn session(store: &mut FlowStore) -> &mut FlowSession {
    let id = store.sessions()[0].id;
    store.get_mut(id).unwrap()
}

fn overlap(map: &MapLayout) -> bool {
    let apart = |a: &MapBox, b: &MapBox| {
        a.x + a.width <= b.x
            || b.x + b.width <= a.x
            || a.y + a.height <= b.y
            || b.y + b.height <= a.y
    };
    let pairs = (0..map.boxes.len()).flat_map(|i| (0..i).map(move |j| (i, j)));
    pairs
        .into_iter()
        .any(|(i, j)| !apart(&map.boxes[i], &map.boxes[j]))
}

#[test]
fn the_hub_stays_in_the_middle_whatever_is_around_it() {
    let hub = |count: usize| {
        let mut store = store(&[count]);
        let map = MapView::default().layout(session(&mut store), SIZES);
        let b = map.find("p0").unwrap().clone();
        (
            b.x + b.width / 2,
            b.middle_row(),
            map.width / 2,
            map.height / 2,
        )
    };
    for count in 0..20 {
        let (x, y, middle_x, middle_y) = hub(count);
        assert_eq!((x, y), (middle_x, middle_y), "{count} nodes");
    }
    assert_eq!(hub(1).0, hub(8).0);
    assert_eq!(hub(1).1, hub(8).1);
}

#[test]
fn eight_nodes_and_their_hub_fit_the_smallest_terminal() {
    let mut store = store(&[8]);
    for sizes in [SIZES, SMALL] {
        let map = MapView::default().layout(session(&mut store), sizes);
        assert!(
            map.width <= sizes.view.0 && map.height <= sizes.view.1,
            "{map:?}"
        );
        assert_eq!(map.boxes.len(), 9);
        assert!(!overlap(&map));
    }
}

#[test]
fn cards_never_overlap_and_far_ones_leave_the_middle_column_free() {
    for agents in [vec![30], vec![3, 0, 9], vec![12, 12]] {
        let mut store = store(&agents);
        let map = MapView::default().layout(session(&mut store), SIZES);
        assert_eq!(map.boxes.len(), agents.iter().sum::<usize>() + agents.len());
        assert!(!overlap(&map));
    }
    let mut store = store(&[30]);
    let map = MapView::default().layout(session(&mut store), SIZES);
    let hub = map.find("p0").unwrap().clone();
    let above_and_below = map.boxes.iter().filter(|b| b.x == hub.x).count();
    assert_eq!(above_and_below, 3);
}

#[test]
fn with_several_hubs_each_opens_its_own_map_and_goes_back() {
    let mut store = store(&[2, 3]);
    let session = session(&mut store);
    let mut view = MapView::default();
    let all = view.layout(session, SIZES);
    assert_eq!((all.boxes.len(), all.level.as_deref()), (7, None));
    let _ = view.select(session, "p1");
    let map = view.layout(session, SIZES);
    assert!(view.enter_group(session, &map));
    let inside = view.layout(session, SIZES);
    assert_eq!(inside.level.as_deref(), Some("title of p1"));
    assert_eq!(inside.boxes.len(), 4);
    assert!(!view.enter_group(session, &inside), "already inside");
    let _ = view.select(session, "p1-0");
    assert!(view.leave_group(session));
    assert_eq!(view.layout(session, SIZES).selected().unwrap().id, "p1");
    let _ = view.select(session, "p1-0");
    let map = view.layout(session, SIZES);
    assert!(!view.enter_group(session, &map), "only a hub has a map");
}

#[test]
fn entering_a_hub_starts_on_the_node_that_needs_attention() {
    let mut store = store(&[2, 3]);
    let session = session(&mut store);
    let waiting = session.nodes.iter_mut().find(|n| n.id == "p1-2").unwrap();
    waiting.card.as_mut().unwrap().style = FlowStyle::Warn;
    let mut view = MapView::default();
    let _ = view.select(session, "p1");
    let map = view.layout(session, SIZES);
    assert!(view.enter_group(session, &map));
    assert_eq!(view.layout(session, SIZES).selected().unwrap().id, "p1-2");
}

#[test]
fn the_only_hub_is_the_root() {
    let mut store = store(&[2]);
    let session = session(&mut store);
    let mut view = MapView::default();
    let _ = view.select(session, "p0");
    let map = view.layout(session, SIZES);
    assert!(!view.enter_group(session, &map));
    let _ = view.select(session, "p0-1");
    view.whole(session, SIZES, SIZES.view);
    assert_eq!(view.layout(session, SIZES).selected().unwrap().id, "p0");
}

#[test]
fn moves_go_by_position() {
    let mut store = store(&[4]);
    let session = session(&mut store);
    let mut view = MapView::default();
    for (direction, wanted) in [
        (MapDirection::Up, "p0-0"),
        (MapDirection::Down, "p0"),
        (MapDirection::Right, "p0-1"),
        (MapDirection::Left, "p0"),
        (MapDirection::Down, "p0-2"),
        (MapDirection::Up, "p0"),
        (MapDirection::Left, "p0-3"),
    ] {
        assert!(view.select_toward(session, SIZES, direction));
        let map = view.layout(session, SIZES);
        assert_eq!(map.selected().unwrap().id, wanted, "{direction:?}");
    }
    assert!(!view.select_toward(session, SIZES, MapDirection::Left));
}

#[test]
fn a_loop_and_a_node_that_went_away_still_give_a_map() {
    let mut store = store(&[2]);
    let session = session(&mut store);
    session.edges.push(FlowEdgeState {
        from: "p0-0".to_owned(),
        to: "p0".to_owned(),
        label: None,
        tags: Vec::new(),
        style: FlowStyle::Default,
    });
    let view = MapView {
        selected: Some("gone".to_owned()),
        level: Some("gone".to_owned()),
        ..MapView::default()
    };
    let map = view.layout(session, SIZES);
    assert_eq!(map.boxes.len(), 3);
    assert_eq!(map.selected().unwrap().id, "p0");
}

#[test]
fn the_map_never_takes_the_place_of_a_step_card() {
    let mut store = store(&[1]);
    assert!(store.active().is_none());
    assert_eq!(store.sessions()[0].mode, FlowViewMode::Map);
    let tour = FlowOpenSpec {
        nodes: vec![node("start", FlowBorder::None)],
        ..FlowOpenSpec::default()
    };
    let tour = store.open("tour", tour).unwrap();
    let map = store.sessions()[0].id;
    store.focus("harness", map, None, None).unwrap();
    assert_eq!(store.active().unwrap().id, tour);
    assert_eq!(store.close_active(), Some(("tour".to_owned(), tour)));
    assert_eq!(store.close_active(), None);
}

#[test]
fn a_card_with_too_much_text_is_refused() {
    let mut big = node("big", FlowBorder::None);
    big.card.as_mut().unwrap().lines = vec![Vec::new(); 5];
    let mut long = node("long", FlowBorder::None);
    long.card.as_mut().unwrap().label = "x".repeat(25);
    for bad in [big, long] {
        let spec = FlowOpenSpec {
            nodes: vec![bad],
            layout: FlowLayout::Around,
            ..FlowOpenSpec::default()
        };
        assert!(FlowStore::new().open("harness", spec).is_err());
    }
}

fn edge(from: &str, to: &str, style: FlowStyle) -> FlowEdgeState {
    FlowEdgeState {
        from: from.to_owned(),
        to: to.to_owned(),
        label: Some("both change find()".to_owned()),
        tags: Vec::new(),
        style,
    }
}

#[test]
fn a_link_has_the_style_of_its_edge() {
    let mut store = store(&[2]);
    let session = session(&mut store);
    session.edges[1].style = FlowStyle::Accent;
    let map = MapView::default().layout(session, SIZES);
    let styles: Vec<_> = map.links.iter().map(|l| (l.tree, l.style)).collect();
    let wanted = [(true, FlowStyle::Default), (true, FlowStyle::Accent)];
    assert_eq!(styles, wanted);
}

#[test]
fn two_cards_around_one_hub_can_be_linked() {
    let mut store = store(&[2, 1]);
    let session = session(&mut store);
    session.edges.push(edge("p0-0", "p0-1", FlowStyle::Risk));
    // Its other end is on another hub's map, and back to the hub is a link
    // it has already.
    session.edges.push(edge("p0-0", "p1-0", FlowStyle::Risk));
    session.edges.push(edge("p0-1", "p0", FlowStyle::Risk));
    let view = MapView {
        level: Some("p0".to_owned()),
        ..MapView::default()
    };
    let map = view.layout(session, SIZES);
    let extra: Vec<_> = map.links.iter().filter(|l| !l.tree).collect();
    assert_eq!(extra.len(), 1, "{extra:?}");
    let whole = MapView::default().layout(session, SIZES);
    assert!(
        whole.links.iter().all(|l| l.tree),
        "only on the hub's own map"
    );
    let ends = [extra[0].from, extra[0].to].map(|i| map.boxes[i].id.as_str());
    assert_eq!(ends, ["p0-0", "p0-1"]);
    assert_eq!(extra[0].label.as_deref(), Some("both change find()"));
}

#[test]
fn the_whole_map_is_behind_a_hubs_own_with_the_hub_behind_itself() {
    let mut store = store(&[2, 3, 1]);
    let session = session(&mut store);
    let whole = MapView::default().layout(session, SIZES);
    assert_eq!(whole.behind, []);
    let view = MapView {
        level: Some("p1".to_owned()),
        ..MapView::default()
    };
    let map = view.layout(session, SIZES);
    assert_eq!(map.behind.len(), whole.boxes.len());
    let hub = map.find("p1").unwrap();
    let same = whole.boxes.iter().position(|b| b.id == "p1").unwrap();
    let shape = map.behind[same];
    let at = (hub.x.cast_signed(), hub.y.cast_signed());
    assert_eq!((shape.x, shape.y), at);
    assert!(shape.holds(at.0, at.1) && !shape.holds(at.0 - 1, at.1));
}
