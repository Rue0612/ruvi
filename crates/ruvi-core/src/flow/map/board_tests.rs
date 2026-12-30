use super::*;
use crate::flow::{
    FlowActionState, FlowCardState, FlowEdgeState, FlowError, FlowNodeKind, FlowNodeState,
    FlowOpenSpec, FlowPlace, FlowSpan, FlowStore, FlowTarget, FlowUpdateSpec, FlowViewMode,
    MAX_FLOW_COLUMNS,
};

/// The map's part of a terminal with 130 columns.
const WIDE: MapSizes = sizes(130, 28);
/// The map's part of one with 88.
const NARROW: MapSizes = sizes(88, 28);

const fn sizes(cols: usize, rows: usize) -> MapSizes {
    MapSizes {
        textwidth: 80,
        view: (cols, rows),
        line_detour: 30,
    }
}

fn column(label: &str) -> FlowColumnState {
    FlowColumnState {
        label: label.to_owned(),
        style: FlowStyle::Default,
    }
}

fn node(id: &str, group: Option<&str>) -> FlowNodeState {
    FlowNodeState {
        id: id.to_owned(),
        title: format!("Title of {id}"),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: vec![FlowActionState {
            id: "open".to_owned(),
            label: "Open".to_owned(),
            key: None,
            input: false,
            placeholder: None,
            section: None,
        }],
        group: group.map(str::to_owned),
        tags: Vec::new(),
        card: Some(FlowCardState {
            label: id.to_owned(),
            lines: vec![vec![FlowSpan::default()]],
            ..FlowCardState::default()
        }),
    }
}

const COLUMNS: [&str; 5] = ["Waits", "Free", "Doing", "Needs you", "Done"];

/// A project in the middle of its map, with a task in every column but
/// "Free".
fn spec() -> FlowOpenSpec {
    let tasks = [
        ("T1", "Doing"),
        ("T2", "Waits"),
        ("T3", "Doing"),
        ("T4", "Done"),
        ("T5", "Needs you"),
        ("T6", "Waits"),
    ];
    let mut nodes = vec![node("plan", None)];
    nodes.extend(tasks.map(|(id, group)| node(id, Some(group))));
    let edges = tasks.map(|(id, _)| FlowEdgeState {
        from: "plan".to_owned(),
        to: id.to_owned(),
        label: None,
        tags: Vec::new(),
        style: FlowStyle::Default,
    });
    FlowOpenSpec {
        nodes,
        edges: edges.to_vec(),
        layout: FlowLayout::Columns,
        columns: COLUMNS.map(column).to_vec(),
        ..FlowOpenSpec::default()
    }
}

fn open(spec: FlowOpenSpec) -> FlowSession {
    let mut store = FlowStore::new();
    let id = store.open("plan", spec).expect("opens");
    store.get(id).expect("is there").clone()
}

fn selected(view: &MapView, session: &FlowSession) -> String {
    let map = view.layout_cached(session, WIDE);
    map.selected().expect("one is selected").id.clone()
}

#[test]
fn a_board_has_a_column_for_each_state_also_with_no_card() {
    let session = open(spec());
    let map = MapView::opening(&session).layout(&session, WIDE);
    let columns: Vec<_> = map.columns.iter().map(|c| (&*c.label, c.cards)).collect();
    let expected = [
        ("Waits", 2),
        ("Free", 0),
        ("Doing", 2),
        ("Needs you", 1),
        ("Done", 1),
    ];
    assert_eq!(columns, expected);
    // Five columns of one width fill the view, and nothing links them.
    assert!(map.columns.iter().all(|c| c.width == 25));
    assert_eq!(map.columns[4].x, 104);
    assert_eq!((map.width, map.height, map.links.len()), (130, 28, 0));
}

#[test]
fn cards_stand_one_under_the_other_in_the_order_of_the_flow() {
    let session = open(spec());
    let map = MapView::opening(&session).layout(&session, WIDE);
    let ids: Vec<_> = map.boxes.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["T2", "T6", "T1", "T3", "T5", "T4"]);
    let (first, second) = (map.find("T1").unwrap(), map.find("T3").unwrap());
    // The label has a row of its own, then the title and one line.
    assert_eq!((first.x, first.y, first.height), (52, 4, 3));
    assert_eq!((second.x, second.y), (52, 8));
    // The card in the middle of the map has no column.
    assert_eq!(map.find("plan"), None);
}

#[test]
fn a_narrow_board_scrolls_to_the_columns_that_do_not_fit() {
    let mut session = open(spec());
    let mut view = MapView::opening(&session);
    let map = view.layout(&session, NARROW);
    assert_eq!((map.columns[0].width, map.columns[4].x), (21, 88));
    assert_eq!(view.placement(&map, NARROW.view).scroll_x, 0);
    assert!(view.select(&mut session, "T4"));
    let map = view.layout(&session, NARROW);
    view.center_selected(&map, NARROW.view);
    assert_eq!(view.placement(&map, NARROW.view).scroll_x, 21);
}

#[test]
fn a_group_that_is_no_column_still_shows() {
    let mut spec = spec();
    spec.nodes.push(node("T7", Some("Dropped")));
    let session = open(spec);
    let map = MapView::opening(&session).layout(&session, WIDE);
    let last = map.columns.last().expect("columns");
    assert_eq!((last.label.as_str(), last.cards), ("Dropped", 1));
}

#[test]
fn keys_go_along_a_column_and_to_the_next_one_with_cards() {
    let mut session = open(spec());
    let mut view = MapView::opening(&session);
    let mut go = |direction| {
        let moved = view.select_toward(&mut session, WIDE, direction);
        moved.then(|| selected(&view, &session))
    };
    let to = |id: &str| Some(id.to_owned());
    assert_eq!(go(MapDirection::Down), to("T6"));
    // Never out of the column.
    assert_eq!(go(MapDirection::Down), None);
    // "Free" is empty, and the card on the same row is the nearest.
    assert_eq!(go(MapDirection::Right), to("T3"));
    assert_eq!(go(MapDirection::Right), to("T5"));
    assert_eq!(go(MapDirection::Right), to("T4"));
    assert_eq!(go(MapDirection::Right), None);
    assert_eq!(go(MapDirection::Left), to("T5"));
}

#[test]
fn a_far_row_does_not_skip_a_column() {
    let mut spec = spec();
    for n in 0..8 {
        spec.nodes.push(node(&format!("W{n}"), Some("Waits")));
        spec.nodes.push(node(&format!("D{n}"), Some("Done")));
    }
    spec.active = Some("W7".to_owned());
    let mut session = open(spec);
    let mut view = MapView::opening(&session);
    assert!(view.select_toward(&mut session, WIDE, MapDirection::Right));
    assert_eq!(selected(&view, &session), "T3");
}

#[test]
fn next_and_previous_follow_the_columns() {
    let mut session = open(spec());
    let mut view = MapView::opening(&session);
    let mut seen = vec![selected(&view, &session)];
    while view.select_in_lesson(&mut session, WIDE, true) {
        seen.push(selected(&view, &session));
    }
    assert_eq!(seen, ["T2", "T6", "T1", "T3", "T5", "T4"]);
    assert!(view.select_in_lesson(&mut session, WIDE, false));
    assert_eq!(selected(&view, &session), "T5");
    view.whole(&mut session, WIDE, WIDE.view);
    assert_eq!(selected(&view, &session), "T2");
}

#[test]
fn the_card_stays_selected_from_the_board_to_the_map_and_back() {
    let mut session = open(spec());
    let mut view = MapView::opening(&session);
    assert!(view.select(&mut session, "T5"));
    assert!(session.has_map_and_board());
    assert!(view.show_as(&mut session, FlowLayout::Around, WIDE, WIDE.view));
    let map = view.layout(&session, WIDE);
    assert_eq!((map.shape, map.links.len()), (FlowLayout::Around, 6));
    assert_eq!(selected(&view, &session), "T5");
    assert!(!view.show_as(&mut session, FlowLayout::Around, WIDE, WIDE.view));
    assert!(view.show_as(&mut session, FlowLayout::Columns, WIDE, WIDE.view));
    assert_eq!(selected(&view, &session), "T5");
}

#[test]
fn from_the_board_to_a_card_of_an_inner_map() {
    let place = |column, row| Some(FlowPlace { column, row });
    let mut spec = spec();
    for (at, node) in spec.nodes.iter_mut().enumerate() {
        let card = node.card.as_mut().expect("a card");
        if at == 0 {
            card.place = place(0, 0);
            card.opens = Some("Now".to_owned());
        } else {
            card.place = place(i16::try_from(at).unwrap() - 1, 0);
            card.map = Some("Now".to_owned());
        }
    }
    let mut session = open(spec);
    let mut view = MapView::opening(&session);
    assert!(view.select(&mut session, "T3"));
    assert!(view.show_as(&mut session, FlowLayout::Around, WIDE, WIDE.view));
    assert_eq!(view.level.as_deref(), Some("Now"));
    assert_eq!(selected(&view, &session), "T3");
    // The board has no levels.
    assert!(view.show_as(&mut session, FlowLayout::Columns, WIDE, WIDE.view));
    assert_eq!((view.level.as_deref(), view.came.len()), (None, 0));
    assert_eq!(selected(&view, &session), "T3");
}

#[test]
fn a_flow_with_only_a_board_has_no_map() {
    let mut spec = spec();
    spec.edges.clear();
    let mut session = open(spec);
    assert!(!session.has_map_and_board());
    let mut view = MapView::opening(&session);
    assert!(!view.show_as(&mut session, FlowLayout::Around, WIDE, WIDE.view));
    assert_eq!(session.layout, FlowLayout::Columns);
}

#[test]
fn an_empty_board_has_its_columns_and_takes_every_key() {
    let mut spec = spec();
    spec.nodes.truncate(1);
    spec.edges.clear();
    let mut session = open(spec);
    let mut view = MapView::opening(&session);
    let map = view.layout(&session, WIDE);
    assert_eq!((map.boxes.len(), map.columns.len()), (0, 5));
    assert!(!view.select_toward(&mut session, WIDE, MapDirection::Down));
    assert!(!view.select_in_lesson(&mut session, WIDE, true));
    assert!(!view.zoom_out(&session));
    assert!(!view.enter_group(&mut session, &map));
    view.whole(&mut session, WIDE, WIDE.view);
    view.frame(&session, WIDE, WIDE.view);
}

#[test]
fn an_update_changes_the_columns_and_moves_a_card() {
    let mut store = FlowStore::new();
    let id = store.open("plan", spec()).unwrap();
    let update = FlowUpdateSpec {
        columns: Some(vec![column("Done"), column("Doing")]),
        upsert_nodes: vec![node("T1", Some("Done"))],
        ..FlowUpdateSpec::default()
    };
    store.update("plan", id, update).unwrap();
    let session = store.get(id).unwrap();
    assert_eq!(session.mode, FlowViewMode::Map);
    let map = MapView::opening(session).layout(session, WIDE);
    let first = &map.columns[0];
    assert_eq!((first.label.as_str(), first.cards), ("Done", 2));
    assert_eq!(map.find("T1").unwrap().x, first.x);
}

#[test]
fn columns_have_limits_and_names_of_their_own() {
    let mut store = FlowStore::new();
    let mut with = |columns: Vec<FlowColumnState>| {
        let spec = FlowOpenSpec { columns, ..spec() };
        store.open("plan", spec).unwrap_err()
    };
    let twice = with(vec![column("Doing"), column("Doing")]);
    assert_eq!(twice, FlowError::InvalidId("Doing".to_owned()));
    assert_eq!(with(vec![column("")]), FlowError::InvalidId(String::new()));
    let many = (0..=MAX_FLOW_COLUMNS).map(|n| column(&n.to_string()));
    assert_eq!(with(many.collect()), FlowError::TooManyColumns);
}
