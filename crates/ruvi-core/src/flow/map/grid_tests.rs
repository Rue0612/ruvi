use super::super::{MapDirection, MapSizes, MapView};
use crate::flow::{
    FlowCardState, FlowEdgeState, FlowLayout, FlowNodeKind, FlowNodeState, FlowOpenSpec, FlowPlace,
    FlowSession, FlowSpan, FlowStore, FlowStyle, FlowTarget,
};

/// Four whole cards beside each other and five under each other.
const VIEW: (usize, usize) = (100, 25);
const SIZES: MapSizes = MapSizes {
    textwidth: 80,
    view: VIEW,
    line_detour: 0,
};

fn node(column: i16, row: i16) -> FlowNodeState {
    let line = FlowSpan {
        text: "counts".to_owned(),
        ..FlowSpan::default()
    };
    FlowNodeState {
        id: format!("{column}.{row}"),
        title: format!("{column}.{row}"),
        body: String::new(),
        kind: FlowNodeKind::Explain,
        target: FlowTarget::None,
        actions: Vec::new(),
        group: None,
        tags: Vec::new(),
        card: Some(FlowCardState {
            place: Some(FlowPlace { column, row }),
            lines: vec![vec![line]],
            ..FlowCardState::default()
        }),
    }
}

/// Eight columns and eight rows of cards with these links.
fn session(links: &[(&str, &str)], active: &str) -> FlowSession {
    let edge = |(from, to): &(&str, &str)| FlowEdgeState {
        from: (*from).to_owned(),
        to: (*to).to_owned(),
        label: None,
        tags: Vec::new(),
        style: FlowStyle::Default,
    };
    let spec = FlowOpenSpec {
        nodes: (0..64).map(|n| node(n % 8, n / 8)).collect(),
        edges: links.iter().map(edge).collect(),
        active: Some(active.to_owned()),
        layout: FlowLayout::Grid,
        ..FlowOpenSpec::default()
    };
    let mut store = FlowStore::new();
    let id = store.open("p", spec).unwrap();
    store.get(id).unwrap().clone()
}

fn go(view: &mut MapView, session: &mut FlowSession, id: &str) -> (usize, usize) {
    let _ = view.select(session, id);
    let map = view.layout(session, SIZES);
    view.center_selected(&map, VIEW);
    let at = view.placement(&map, VIEW);
    (at.scroll_x / 25, at.scroll_y / 5)
}

#[test]
fn only_the_selected_cards_links_show_and_the_others_dim() {
    let links = [
        ("0.0", "1.1"),
        ("1.1", "2.2"),
        ("3.3", "1.1"),
        ("1.1", "3.3"),
        ("5.5", "6.6"),
    ];
    let session = session(&links, "1.1");
    let map = MapView::opening(&session).layout(&session, SIZES);
    assert_eq!(map.links.len(), 4);
    let bare = |id: &str| {
        map.find(id)
            .unwrap()
            .card
            .as_ref()
            .unwrap()
            .lines
            .is_empty()
    };
    assert!(bare("1.1") && bare("0.0"), "a name and nothing else");
    assert_eq!(map.trail.last().unwrap(), "1.1");
    assert!(map.find("5.5").unwrap().dimmed);
    assert!(!map.find("0.0").unwrap().dimmed);
}

#[test]
fn a_card_keeps_its_cell_whatever_is_selected() {
    let mut session = session(&[("0.0", "7.7")], "0.0");
    let mut view = MapView::opening(&session);
    let places =
        |map: &super::MapLayout| -> Vec<_> { map.boxes.iter().map(|b| (b.x, b.y)).collect() };
    let before = places(&view.layout(&session, SIZES));
    let _ = view.select(&mut session, "7.7");
    assert_eq!(places(&view.layout(&session, SIZES)), before);
}

#[test]
fn the_view_goes_where_most_links_are() {
    let links = [
        ("4.4", "7.4"),
        ("4.4", "7.5"),
        ("4.4", "7.6"),
        ("4.4", "0.4"),
    ];
    let mut session = session(&links, "0.0");
    let mut view = MapView::opening(&session);
    assert_eq!(go(&mut view, &mut session, "0.0"), (0, 0));
    let (x, y) = go(&mut view, &mut session, "4.4");
    assert_eq!(x, 4, "the three at the right, not the one at the left");
    assert_eq!(y, 2, "no further than the lowest of them needs");
}

#[test]
fn the_view_stays_when_moving_brings_too_little() {
    // From 3.3, one more card shows if the view moves one to the right.
    let mut few = session(&[("3.3", "4.3"), ("3.3", "2.3")], "0.0");
    let mut view = MapView::opening(&few);
    assert_eq!(go(&mut view, &mut few, "2.2"), (0, 0));
    assert_eq!(go(&mut view, &mut few, "3.3"), (0, 0));
    let mut more = session(&[("3.3", "4.3"), ("3.3", "4.2")], "0.0");
    let mut view = MapView::opening(&more);
    assert_eq!(go(&mut view, &mut more, "2.2"), (0, 0));
    assert_eq!(go(&mut view, &mut more, "3.3"), (1, 0));
}

#[test]
fn a_card_off_the_screen_comes_whole() {
    let mut session = session(&[], "0.0");
    let mut view = MapView::opening(&session);
    assert_eq!(go(&mut view, &mut session, "4.0"), (1, 0));
    assert_eq!(go(&mut view, &mut session, "4.7"), (1, 3));
}

#[test]
fn a_view_smaller_than_a_card_or_larger_than_the_map_works() {
    let session = session(&[("0.0", "1.1")], "3.3");
    let map = MapView::opening(&session).layout(&session, SIZES);
    let view = MapView::default();
    let small = view.placement(&map, (10, 2));
    let b = map.find("3.3").unwrap();
    assert_eq!((small.scroll_x, small.scroll_y), (b.x, b.y));
    let large = view.placement(&map, (map.width + 20, map.height + 10));
    assert_eq!(large.origin(), (-10, -5));
}

#[test]
fn the_keys_go_to_the_card_beside() {
    let mut session = session(&[], "2.2");
    let mut view = MapView::opening(&session);
    for (direction, to) in [
        (MapDirection::Right, "3.2"),
        (MapDirection::Down, "3.3"),
        (MapDirection::Left, "2.3"),
        (MapDirection::Up, "2.2"),
    ] {
        assert!(view.select_toward(&mut session, SIZES, direction));
        assert_eq!(view.selected.as_deref(), Some(to));
    }
}

/// A card with no place takes one beside the first, which can be to its left:
/// no two cards share a cell.
#[test]
fn a_card_with_no_place_has_a_cell_of_its_own() {
    let mut session = session(&[], "0.0");
    for id in ["new", "other"] {
        let mut new = node(0, 0);
        new.id = id.to_owned();
        new.card.as_mut().unwrap().place = None;
        session.nodes.push(new);
    }
    let map = MapView::default().layout(&session, SIZES);
    let cells: std::collections::BTreeSet<_> = map.boxes.iter().map(|b| (b.x, b.y)).collect();
    assert_eq!(cells.len(), session.nodes.len());
    let ends = map.boxes.iter().map(|b| (b.x + b.width, b.y + b.height));
    for (right, bottom) in ends {
        assert!(right <= map.width && bottom <= map.height);
    }
}
