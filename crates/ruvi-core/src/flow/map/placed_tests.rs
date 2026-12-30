use super::super::MapBox;
use super::super::around::{CARD_COLUMN_GAP, MAX_CARD_WIDTH};
use super::super::columns::{BEYOND_WIDTH, COMFORTABLE_WIDTH};
use super::*;
use crate::flow::{
    FlowBorder, FlowEdgeState, FlowError, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowStore,
    FlowTarget, FlowUpdateSpec, MAX_FLOW_NODES, MAX_PLACE,
};

/// The map's part of a 100x28 terminal.
pub(in crate::flow::map) const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: (100, 23),
    line_detour: 30,
};

/// A card on `map`, `place` columns and rows from its middle.
fn node(id: &str, map: &str, place: Option<(i16, i16)>, opens: &str) -> FlowNodeState {
    let named = |name: &str| (!name.is_empty()).then(|| name.to_owned());
    FlowNodeState {
        id: id.to_owned(),
        title: format!("title of {id}"),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(FlowCardState {
            border: FlowBorder::Rounded,
            map: named(map),
            place: place.map(|(column, row)| FlowPlace { column, row }),
            opens: named(opens),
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

/// A project with two teams, one on each side, and a goal both work on.
pub(in crate::flow::map) fn teams() -> FlowStore {
    let nodes = vec![
        node("project", "", Some((0, 0)), ""),
        node("a", "", Some((1, 0)), "team-a"),
        node("b", "", Some((-1, 0)), "team-b"),
        node("a.hub", "team-a", Some((0, 0)), ""),
        node("a.goal", "team-a", Some((-1, 0)), "goal"),
        node("a.own", "team-a", Some((1, 1)), ""),
        node("a.b", "team-a", Some((-2, 0)), "team-b"),
        node("b.hub", "team-b", Some((0, 0)), ""),
        node("b.goal", "team-b", Some((1, 0)), "goal"),
        node("goal.hub", "goal", Some((0, 0)), ""),
        node("goal.agent", "goal", Some((-1, 0)), ""),
    ];
    let edges = [
        ("project", "a"),
        ("project", "b"),
        ("a.hub", "a.goal"),
        ("a.hub", "a.own"),
        ("a.goal", "a.b"),
        ("b.hub", "b.goal"),
        ("goal.hub", "goal.agent"),
    ];
    open(nodes, edges.map(|(a, b)| edge(a, b)).to_vec()).unwrap()
}

fn open(nodes: Vec<FlowNodeState>, edges: Vec<FlowEdgeState>) -> Result<FlowStore, FlowError> {
    let spec = FlowOpenSpec {
        layout: FlowLayout::Around,
        nodes,
        edges,
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::new();
    store.open("harness", spec)?;
    Ok(store)
}

pub(in crate::flow::map) fn session(store: &mut FlowStore) -> &mut FlowSession {
    let id = store.sessions()[0].id;
    store.get_mut(id).unwrap()
}

fn ids(map: &MapLayout) -> Vec<&str> {
    map.boxes.iter().map(|b| b.id.as_str()).collect()
}

fn selected(map: &MapLayout) -> Option<&str> {
    map.boxes.iter().find(|b| b.selected).map(|b| b.id.as_str())
}

#[test]
fn each_map_shows_its_own_cards() {
    let mut store = teams();
    let session = session(&mut store);
    let mut view = MapView::default();
    assert_eq!(ids(&view.layout(session, SIZES)), ["project", "a", "b"]);
    assert!(view.enter_placed(session, "a"));
    let map = view.layout(session, SIZES);
    assert_eq!(ids(&map), ["a.hub", "a.goal", "a.own", "a.b"]);
    assert_eq!(map.trail, ["title of project", "title of a.hub"]);
    assert!(!map.behind.is_empty(), "the map it came from is behind");
}

#[test]
fn a_card_goes_where_its_place_says() {
    let mut store = teams();
    let session = session(&mut store);
    let map = MapView::default().layout(session, SIZES);
    let at = |id| map.find(id).unwrap();
    assert!(at("b").x < at("project").x && at("project").x < at("a").x);
    assert_eq!(at("a").y, at("project").y);
}

#[test]
fn a_card_stays_where_it_is_on_screen_when_others_come_and_go() {
    let mut store = teams();
    let on_screen = |store: &mut FlowStore| {
        let view = MapView::default();
        let map = view.layout(session(store), SIZES);
        let a = map.find("a").unwrap();
        view.placement(&map, SIZES.view)
            .to_view((a.x, a.y), SIZES.view)
    };
    let before = on_screen(&mut store);
    assert!(before.is_some());
    let id = store.sessions()[0].id;
    let more = FlowUpdateSpec {
        upsert_nodes: vec![
            node("c", "", Some((0, -2)), ""),
            node("d", "", None, ""),
            node("e", "", Some((-2, 1)), ""),
        ],
        remove_nodes: vec!["b".to_owned()],
        ..FlowUpdateSpec::default()
    };
    store.update("harness", id, more).unwrap();
    assert_eq!(on_screen(&mut store), before);
}

#[test]
fn a_card_without_a_free_place_takes_one_no_other_has() {
    let nodes = vec![
        node("hub", "", Some((0, 0)), ""),
        node("one", "", Some((1, 0)), ""),
        node("same", "", Some((1, 0)), ""),
        node("none", "", None, ""),
    ];
    let mut store = open(nodes, Vec::new()).unwrap();
    let cards = cards_of(session(&mut store), None);
    let places: BTreeSet<_> = cards.iter().map(|(_, at)| *at).collect();
    assert_eq!(places.len(), 4);
    assert_eq!(cards[1].1, FlowPlace { column: 1, row: 0 });
}

#[test]
fn going_back_ends_on_the_card_that_led_there() {
    let mut store = teams();
    let session = session(&mut store);
    let mut view = MapView::default();
    view.select(session, "a");
    assert!(view.enter_placed(session, "a"));
    assert!(view.enter_placed(session, "a.goal"));
    assert_eq!(view.layout(session, SIZES).trail.len(), 3);
    assert!(view.leave_placed(session));
    assert_eq!(selected(&view.layout(session, SIZES)), Some("a.goal"));
    assert!(view.leave_placed(session));
    assert_eq!(selected(&view.layout(session, SIZES)), Some("a"));
    assert!(!view.leave_placed(session));
}

#[test]
fn a_shared_map_opens_from_each_card_that_names_it() {
    let mut store = teams();
    let session = session(&mut store);
    for team in [("a", "a.goal"), ("b", "b.goal")] {
        let mut view = MapView::default();
        assert!(view.enter_placed(session, team.0));
        assert!(view.enter_placed(session, team.1));
        assert_eq!(
            ids(&view.layout(session, SIZES)),
            ["goal.hub", "goal.agent"]
        );
    }
}

#[test]
fn a_map_on_the_way_here_is_gone_back_to_not_added_again() {
    let mut store = teams();
    let session = session(&mut store);
    let mut view = MapView::default();
    for card in ["a", "a.b", "b.goal"] {
        assert!(view.enter_placed(session, card));
    }
    assert_eq!(view.came.len(), 3);
    // Selected on the outer map: `a` opens the first map on the way.
    assert!(view.enter_placed(session, "a"));
    assert_eq!(view.level.as_deref(), Some("team-a"));
    assert_eq!(view.came.len(), 1);
}

#[test]
fn a_card_beyond_another_is_narrow_and_shows_only_what_it_shares() {
    let mut store = teams();
    let session = session(&mut store);
    let mut view = MapView::default();
    assert!(view.enter_placed(session, "a"));
    let map = view.layout(session, SIZES);
    let other = map.find("a.b").unwrap().clone();
    assert_eq!(other.width, BEYOND_WIDTH);
    view.select(session, "a.b");
    let map = view.layout(session, SIZES);
    assert_eq!(ids(&map), ["a.hub", "a.goal", "a.b"]);
    assert_eq!(map.links.len(), 2);
    let now = map.find("a.b").unwrap();
    assert_eq!((now.x, now.y), (other.x, other.y));
}

#[test]
fn when_an_open_map_ends_the_outer_one_shows() {
    let mut store = teams();
    let mut view = MapView::default();
    assert!(view.enter_placed(session(&mut store), "b"));
    let id = store.sessions()[0].id;
    let gone = FlowUpdateSpec {
        remove_nodes: vec!["b.hub".to_owned(), "b.goal".to_owned()],
        ..FlowUpdateSpec::default()
    };
    store.update("harness", id, gone).unwrap();
    let map = view.layout(session(&mut store), SIZES);
    assert_eq!(ids(&map), ["project", "a", "b"]);
}

#[test]
fn an_update_can_remove_one_edge() {
    let mut store = teams();
    let id = store.sessions()[0].id;
    let before = store.sessions()[0].edges.len();
    let spec = FlowUpdateSpec {
        remove_edges: vec![("project".to_owned(), "a".to_owned())],
        ..FlowUpdateSpec::default()
    };
    store.update("harness", id, spec).unwrap();
    let edges = &store.sessions()[0].edges;
    assert_eq!(edges.len(), before - 1);
    assert!(!edges.contains(&edge("project", "a")));
}

#[test]
fn a_map_of_cards_holds_more_nodes_than_a_tree_but_not_without_end() {
    let many = |count: usize| {
        let nodes = (0..count).map(|n| node(&format!("n{n}"), "", None, ""));
        open(nodes.collect(), Vec::new())
    };
    assert!(many(MAX_FLOW_NODES + 1).is_ok());
    let max = crate::flow::MAX_CARD_NODES;
    assert_eq!(many(max + 1).err(), Some(FlowError::TooManyNodes(max)));
}

#[test]
fn a_place_too_far_is_refused() {
    for place in [(MAX_PLACE + 1, 0), (0, i16::MIN)] {
        let nodes = vec![node("far", "", Some(place), "")];
        assert_eq!(open(nodes, Vec::new()).err(), Some(FlowError::PlaceTooFar));
    }
}

#[test]
fn a_goal_between_two_teams_fits_a_hundred_columns() {
    let nodes = vec![
        node("goal", "", Some((0, 0)), ""),
        node("left", "", Some((-1, 0)), ""),
        node("right", "", Some((1, 0)), ""),
        node("a", "", Some((-2, 0)), ""),
        node("b", "", Some((2, 0)), ""),
    ];
    let edges = [
        ("goal", "left"),
        ("goal", "right"),
        ("left", "a"),
        ("right", "b"),
    ];
    let mut store = open(nodes, edges.map(|(a, b)| edge(a, b)).to_vec()).unwrap();
    let map = MapView::default().layout(session(&mut store), SIZES);
    assert_eq!(map.width, SIZES.view.0);
    for side in ["left", "right"] {
        assert_eq!(map.find(side).unwrap().width, COMFORTABLE_WIDTH);
    }
}

#[test]
fn a_far_card_is_as_wide_as_the_others_when_all_fit() {
    let places = [("hub", 0), ("first", 1), ("second", 2), ("third", 3)];
    let nodes = places.map(|(id, column)| node(id, "", Some((column, 0)), ""));
    let edges = [("hub", "first"), ("first", "second"), ("second", "third")];
    let mut store = open(nodes.to_vec(), edges.map(|(a, b)| edge(a, b)).to_vec()).unwrap();
    // Three columns share the view, with the empty one on the left, and two are further.
    let gaps = 4 * CARD_COLUMN_GAP + 2 * LANE;
    let enough = 5 * COMFORTABLE_WIDTH + gaps;
    for (cols, far, near) in [
        (enough, COMFORTABLE_WIDTH, COMFORTABLE_WIDTH),
        (enough - 1, BEYOND_WIDTH, MAX_CARD_WIDTH),
        (
            5 * MAX_CARD_WIDTH + gaps + 40,
            MAX_CARD_WIDTH,
            MAX_CARD_WIDTH,
        ),
    ] {
        let view = (cols, SIZES.view.1);
        let map = MapView::default().layout(session(&mut store), MapSizes { view, ..SIZES });
        let width = |id| map.find(id).unwrap().width;
        assert_eq!((width("second"), width("third")), (far, far), "{cols}");
        assert_eq!((width("hub"), width("first")), (near, near), "{cols}");
        assert!(map.width <= cols);
    }
}

#[test]
fn from_afar_five_columns_fit_and_every_card_keeps_its_place() {
    let places = [(0, 0), (-2, 0), (-1, -1), (1, 0), (2, 1)];
    let nodes = places.map(|at| node(&format!("{at:?}"), "", Some(at), ""));
    let mut store = open(nodes.to_vec(), Vec::new()).unwrap();
    let session = session(&mut store);
    let mut view = MapView::default();
    let near = view.layout(session, SIZES);
    assert!(near.width > SIZES.view.0);
    assert!(view.zoom_out(session));
    assert!(!view.zoom_out(session), "there is nothing further");
    let far = view.layout(session, SIZES);
    assert!(far.from_afar && far.width <= SIZES.view.0);
    let order = |map: &MapLayout, at: fn(&MapBox) -> usize| {
        let mut boxes: Vec<_> = map.boxes.iter().map(|b| (at(b), b.id.clone())).collect();
        boxes.sort();
        boxes.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
    };
    assert_eq!(order(&near, |b| b.x), order(&far, |b| b.x));
    assert_eq!(order(&near, |b| b.y), order(&far, |b| b.y));
    assert!(view.zoom_in());
    assert_eq!(view.layout(session, SIZES), near);
}

#[test]
fn a_new_far_column_moves_nothing_beside_another_team() {
    let mut store = teams();
    let mut view = MapView::default();
    assert!(view.enter_placed(session(&mut store), "a"));
    for size in [(100, 23), (200, 60)] {
        let sizes = MapSizes {
            view: size,
            line_detour: 30,
            ..SIZES
        };
        let at = |store: &mut FlowStore| {
            let map = view.layout(session(store), sizes);
            let goal = map.find("a.goal").unwrap();
            view.placement(&map, size).to_view((goal.x, goal.y), size)
        };
        let before = at(&mut store);
        let id = store.sessions()[0].id;
        let new = FlowUpdateSpec {
            upsert_nodes: vec![node("a.new", "team-a", Some((2, 0)), "")],
            upsert_edges: vec![edge("a.hub", "a.new")],
            ..FlowUpdateSpec::default()
        };
        store.update("harness", id, new).unwrap();
        assert_eq!(at(&mut store), before, "{size:?}");
        let gone = FlowUpdateSpec {
            remove_nodes: vec!["a.new".to_owned()],
            ..FlowUpdateSpec::default()
        };
        store.update("harness", id, gone).unwrap();
    }
}

#[test]
fn a_view_the_user_moved_stays_when_a_column_comes_on_its_left() {
    let mut store = teams();
    let mut view = MapView::default();
    let wide = node("far", "", Some((2, 0)), "");
    let add = |store: &mut FlowStore, node: FlowNodeState| {
        let id = store.sessions()[0].id;
        let spec = FlowUpdateSpec {
            upsert_nodes: vec![node],
            ..FlowUpdateSpec::default()
        };
        store.update("harness", id, spec).unwrap();
    };
    add(&mut store, wide);
    view.select(session(&mut store), "far");
    let map = view.layout(session(&mut store), SIZES);
    view.keep_visible(&map, SIZES.view);
    let at = |view: &MapView, store: &mut FlowStore| {
        let map = view.layout(session(store), SIZES);
        let far = map.find("far").unwrap();
        view.placement(&map, SIZES.view)
            .to_view((far.x, far.y), SIZES.view)
    };
    let before = at(&view, &mut store);
    assert!(before.is_some());
    add(&mut store, node("left", "", Some((-2, 0)), ""));
    assert_eq!(at(&view, &mut store), before);
}
