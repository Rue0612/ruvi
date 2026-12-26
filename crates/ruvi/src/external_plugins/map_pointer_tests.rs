use ruvi_core::flow::map::MapPlacement;
use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::json;

use super::*;
use crate::external_plugins::PluginUi;

/// A map of cards on an 80x24 screen, gliding for 100 ms.
fn with_map() -> (PluginUi, EditorState) {
    with_layout("around")
}

/// The same with the layout `layout`: `tree` is what a review's map uses.
fn with_layout(layout: &str) -> (PluginUi, EditorState) {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let _ = editor.compute_tab_layout(80, 24);
    let mut ui = PluginUi::default();
    let nodes = json!([
        { "id": "p", "title": "p", "card": { "label": "PROJECT" } },
        { "id": "p/a", "title": "p/a", "card": { "label": "AGENT" } },
    ]);
    let params = json!({ "title": "Map", "layout": layout, "mode": "map", "nodes": nodes,
        "edges": [{ "from": "p", "to": "p/a" }] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let _ = ui.flows.handle_open("harness", params).unwrap();
    let _ = ui.sync_maps(&mut editor);
    let config = RuviConfig {
        map_smooth_scroll_duration: 100,
        ..RuviConfig::default()
    };
    ui.maps.set_motion_options(&config);
    (ui, editor)
}

/// The view cell at the top left of the map, as the keys and drags set it.
fn origin(ui: &mut PluginUi, editor: &EditorState) -> Cells {
    let here = editor.active_tab_id();
    let tab = ui.maps.tabs.iter().find(|t| t.tab == here).unwrap();
    let session = ui
        .flows
        .sessions()
        .iter()
        .find(|s| s.id == tab.flow)
        .unwrap();
    let map = tab.view.layout(session, sizes(editor));
    let size = canvas_size(map_area(editor), session);
    tab.view.placement(&map, size).origin()
}

/// An empty cell of the screen, at the bottom left of the map.
fn empty_spot(editor: &EditorState) -> (u16, u16) {
    let area = map_area(editor);
    (area.col, area.row + area.height - 2)
}

#[test]
fn dragging_empty_space_moves_the_map_with_the_mouse() {
    let (mut ui, editor) = with_map();
    let (x, y) = origin(&mut ui, &editor);
    let (col, row) = empty_spot(&editor);
    assert!(ui.maps.click(&mut ui.flows, &editor, (col, row)));
    assert!(ui.maps.drag(&mut ui.flows, &editor, (col + 6, row - 3)));
    assert_eq!(origin(&mut ui, &editor), (x - 6, y + 3));
    assert!(ui.maps.release());
    assert!(!ui.maps.drag(&mut ui.flows, &editor, (col, row)), "let go");
    assert_eq!(origin(&mut ui, &editor), (x - 6, y + 3));
}

#[test]
fn a_reviews_map_drags_the_same_way() {
    let (mut ui, editor) = with_layout("tree");
    let (x, y) = origin(&mut ui, &editor);
    let (col, row) = empty_spot(&editor);
    assert!(ui.maps.click(&mut ui.flows, &editor, (col, row)));
    assert!(ui.maps.drag(&mut ui.flows, &editor, (col + 4, row - 2)));
    assert_eq!(origin(&mut ui, &editor), (x - 4, y + 2));
}

#[test]
fn a_drag_does_not_glide() {
    let (mut ui, editor) = with_map();
    let now = Instant::now();
    let _ = ui.maps.animate(&ui.flows, &editor, now);
    let (col, row) = empty_spot(&editor);
    let _ = ui.maps.click(&mut ui.flows, &editor, (col, row));
    let _ = ui.maps.drag(&mut ui.flows, &editor, (col + 6, row));
    assert!(!ui.maps.animate(&ui.flows, &editor, now));
    assert_eq!(ui.maps.motion_wait(), None);
}

#[test]
fn a_move_from_the_keys_glides_there_and_then_ruvi_is_idle() {
    let (mut ui, editor) = with_map();
    let now = Instant::now();
    let _ = ui.maps.animate(&ui.flows, &editor, now);
    assert_eq!(ui.maps.motion_wait(), None, "idle at rest");

    let (col, row) = empty_spot(&editor);
    let _ = ui.maps.click(&mut ui.flows, &editor, (col, row));
    let _ = ui.maps.drag(&mut ui.flows, &editor, (col + 20, row));
    let _ = ui.maps.release();
    let _ = ui.maps.animate(&ui.flows, &editor, now);
    let dragged = origin(&mut ui, &editor);
    let here = editor.active_tab_id();
    let (_, view) = ui.maps.view_mut(here).unwrap();
    view.dragged = None;
    view.scrolled = None;
    let home = origin(&mut ui, &editor);
    assert_ne!(home, dragged);

    assert!(ui.maps.animate(&ui.flows, &editor, now));
    let shown = ui.maps.motion.shown(MapPlacement::at(home)).origin();
    assert!(
        shown.0 < home.0 && shown.0 > dragged.0,
        "on the way: {shown:?}"
    );
    assert!(ui.maps.motion_wait().is_some());

    assert!(
        ui.maps
            .animate(&ui.flows, &editor, now + Duration::from_millis(100))
    );
    assert_eq!(ui.maps.motion.shown(MapPlacement::at(home)).origin(), home);
    assert_eq!(ui.maps.motion_wait(), None, "idle again");
}

#[test]
fn without_smooth_scroll_the_map_jumps() {
    let (mut ui, editor) = with_map();
    ui.maps.set_motion_options(&RuviConfig {
        map_smooth_scroll: false,
        ..RuviConfig::default()
    });
    let now = Instant::now();
    let _ = ui.maps.animate(&ui.flows, &editor, now);
    let here = editor.active_tab_id();
    let (_, view) = ui.maps.view_mut(here).unwrap();
    view.dragged = Some((-20, 0));
    assert!(!ui.maps.animate(&ui.flows, &editor, now));
    assert_eq!(ui.maps.motion_wait(), None);
}

#[test]
fn a_glide_slows_down_and_ends() {
    let way = (80, -40);
    let after = |ms| left(way, Duration::from_millis(ms), Duration::from_millis(100));
    assert_eq!(after(0), way);
    assert_eq!(after(50), (10, -5));
    assert_eq!(after(100), (0, 0));
}

fn card_at_place(id: &str, column: i16, row: i16) -> serde_json::Value {
    json!({ "id": id, "title": id,
        "card": { "label": "TEAM", "place": { "column": column, "row": row } } })
}

/// A card shown, then moved by its plugin to another place.
fn with_a_moved_card(smooth: bool) -> (PluginUi, EditorState, Instant) {
    let (mut ui, editor) = with_map();
    let config = RuviConfig {
        map_smooth_scroll: smooth,
        map_smooth_scroll_duration: 100,
        ..RuviConfig::default()
    };
    ui.maps.set_motion_options(&config);
    let now = Instant::now();
    let update = |ui: &mut PluginUi, node| {
        let flow = ui.flows.sessions()[0].id;
        let params = json!({ "flow": flow, "upsertNodes": [node] });
        let params = serde_json::from_value(params).unwrap();
        let _ = ui.flows.handle_update("harness", params).unwrap();
    };
    update(&mut ui, card_at_place("p/a", -1, 0));
    let _ = ui.maps.animate(&ui.flows, &editor, now);
    update(&mut ui, card_at_place("p/a", 1, 0));
    (ui, editor, now)
}

#[test]
fn a_card_that_moves_glides_to_its_new_place() {
    let (mut ui, editor, now) = with_a_moved_card(true);
    assert!(ui.maps.animate(&ui.flows, &editor, now));
    let [(id, (right, down))] = ui.maps.motion.gliding() else {
        panic!("one card glides: {:?}", ui.maps.motion.gliding());
    };
    assert_eq!(id, "p/a");
    assert!(
        *right < 0 && *down == 0,
        "still to the left: {right} {down}"
    );
    assert!(ui.maps.motion_wait().is_some());

    let later = now + Duration::from_millis(100);
    assert!(ui.maps.animate(&ui.flows, &editor, later));
    assert_eq!(ui.maps.motion.gliding(), []);
    assert_eq!(ui.maps.motion_wait(), None, "idle again");
}

#[test]
fn without_smooth_scroll_a_moved_card_jumps() {
    let (mut ui, editor, now) = with_a_moved_card(false);
    assert!(!ui.maps.animate(&ui.flows, &editor, now));
    assert_eq!(ui.maps.motion.gliding(), []);
    assert_eq!(ui.maps.motion_wait(), None);
}
