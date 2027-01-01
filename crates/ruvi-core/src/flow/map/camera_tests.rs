use super::*;
use crate::flow::FlowNodeKind;
use crate::flow::map::{MapBox, MapBoxKind};

/// A map that fits any of the views below, with one card.
fn small_map() -> MapLayout {
    MapLayout {
        width: 40,
        height: 10,
        boxes: vec![MapBox {
            id: "a".to_owned(),
            title: String::new(),
            note: Vec::new(),
            body: Vec::new(),
            kind: MapBoxKind::Node(FlowNodeKind::default()),
            x: 0,
            y: 0,
            width: 10,
            height: 3,
            selected: true,
            dimmed: false,
            row_end: None,
            is_label: false,
            mark: None,
            style: crate::flow::FlowStyle::Default,
            card: None,
        }],
        ..MapLayout::default()
    }
}

#[test]
fn a_map_that_fits_the_view_can_still_be_dragged_past_its_start() {
    let mut view = MapView::default();
    let map = small_map();
    let size = (100, 30);
    let (x, y) = view.placement(&map, size).origin();
    view.drag_to(&map, size, (x + 5, y + 2));
    assert_eq!(view.placement(&map, size).origin(), (x + 5, y + 2));
}

#[test]
fn dragging_never_loses_the_map() {
    let mut view = MapView::default();
    let map = small_map();
    view.drag_to(&map, (100, 30), (1000, 1000));
    let at = view.placement(&map, (100, 30)).origin();
    assert_eq!(at, (40 - 8, 10 - 3), "its far corner stays in the view");
    view.drag_to(&map, (100, 30), (-1000, -1000));
    let at = view.placement(&map, (100, 30)).origin();
    assert_eq!(at, (8 - 100, 3 - 30));
}

#[test]
fn the_pan_keys_go_on_from_where_the_drag_left_the_view() {
    let mut view = MapView::default();
    let map = small_map();
    let size = (100, 30);
    view.drag_to(&map, size, (-20, -4));
    view.pan(&map, MapDirection::Right, size);
    assert_eq!(view.placement(&map, size).origin(), (-12, -4));
}

#[test]
fn zooming_frames_the_map_again() {
    let mut view = MapView::default();
    let map = small_map();
    let centered = view.placement(&map, (100, 30));
    view.drag_to(&map, (100, 30), (3, 3));
    view.reframe();
    assert_eq!(view.placement(&map, (100, 30)), centered);
}

/// A 200x100 map with its one card, 10x3, at `(x, y)`.
fn big_map(x: usize, y: usize) -> MapLayout {
    let mut map = small_map();
    (map.width, map.height) = (200, 100);
    (map.boxes[0].x, map.boxes[0].y) = (x, y);
    map
}

fn centered_on(map: &MapLayout) -> (isize, isize) {
    let mut view = MapView::default();
    view.center_selected(map, (40, 20));
    view.placement(map, (40, 20)).origin()
}

#[test]
fn the_selected_card_is_in_the_middle_of_a_map_bigger_than_the_view() {
    assert_eq!(centered_on(&big_map(100, 50)), (105 - 20, 51 - 10));
}

#[test]
fn at_the_maps_edges_the_view_stops_and_the_card_leaves_the_middle() {
    assert_eq!(centered_on(&big_map(0, 0)), (0, 0));
    assert_eq!(centered_on(&big_map(190, 97)), (160, 80));
    assert_eq!(centered_on(&big_map(100, 0)), (85, 0), "one edge");
}

#[test]
fn a_map_that_fits_does_not_move_with_the_selection() {
    let map = small_map();
    let mut view = MapView::default();
    let before = view.placement(&map, (100, 30));
    view.center_selected(&map, (100, 30));
    assert_eq!(view.placement(&map, (100, 30)), before);
}

#[test]
fn a_key_brings_a_dragged_view_back_to_the_selected_card() {
    let map = big_map(100, 50);
    let mut view = MapView::default();
    view.drag_to(&map, (40, 20), (0, 0));
    view.center_selected(&map, (40, 20));
    assert_eq!(view.placement(&map, (40, 20)).origin(), (85, 41));
}
