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
            body: Vec::new(),
            kind: MapBoxKind::Node(FlowNodeKind::default()),
            x: 0,
            y: 0,
            width: 10,
            height: 3,
            selected: true,
            dimmed: false,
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
fn a_selected_card_dragged_out_of_sight_comes_back_when_it_is_shown() {
    let mut view = MapView::default();
    let map = small_map();
    let size = (20, 8);
    view.drag_to(&map, size, (30, 5));
    view.keep_visible(&map, size);
    assert_eq!(view.placement(&map, size).origin(), (0, 0));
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
