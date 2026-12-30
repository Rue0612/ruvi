//! A flow seen as a map, a board and a timeline, through the map's own commands, keys
//! and mouse.

use ruvi_core::flow::FlowLayout;
use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::{Value, json};

use super::super::flow::FlowOutgoing;
use super::super::map_actions::{NEXT_FILTER, NEXT_WAITING, PREV_FILTER, SELECT_RIGHT, TOGGLE_MAP};
use super::*;

/// Three tasks of a plan in three columns, one of them empty, opened as
/// `layout`. Each task has an action on `b`, and the last waits for the user.
fn plan(layout: &str) -> Value {
    let task = |id: &str, group: &str| {
        json!({ "id": id, "title": id, "group": group,
            "card": { "label": "TASK", "stage": "Now", "waits": id == "T3" },
            "actions": [{ "id": "block", "label": "block", "key": "b" }] })
    };
    json!({ "title": "Plan", "layout": layout,
        "columns": [{ "label": "Free" }, { "label": "Doing" }, { "label": "Done", "style": "ok" }],
        "stages": [{ "label": "Now" }],
        "nodes": [{ "id": "plan", "title": "plan", "card": { "label": "PLAN" } },
            task("T1", "Doing"), task("T2", "Free"), task("T3", "Doing")],
        "edges": [{ "from": "plan", "to": "T1" }, { "from": "plan", "to": "T2" },
            { "from": "plan", "to": "T3" }] })
}

fn open(params: Value) -> (PluginUi, EditorState) {
    let mut editor = EditorState::new();
    editor.open_text("mine\n", None);
    let _ = editor.compute_tab_layout(100, 24);
    let mut ui = PluginUi::default();
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let _ = ui.flows.handle_open("harness", params).unwrap();
    let _ = ui.sync_maps(&mut editor);
    ui.sync_card_keys(&editor, &registry());
    (ui, editor)
}

fn registry() -> KeymapRegistry {
    let mut registry = KeymapRegistry::new();
    let features = crate::keymaps::Features {
        file_tree: None,
        terminal: false,
    };
    crate::keymaps::register_feature_defaults(&mut registry, features);
    registry
}

/// What the tab shows, and the selected card.
fn shown(ui: &mut PluginUi, editor: &EditorState) -> (FlowLayout, String) {
    let (_, _, map) = layout_here(&mut ui.maps, &mut ui.flows, editor).unwrap();
    (map.shape, map.selected().unwrap().id.clone())
}

fn tab(ui: &mut PluginUi, editor: &mut EditorState) -> (FlowLayout, String) {
    assert_eq!(ui.map_command(NEXT_FILTER, editor), None);
    shown(ui, editor)
}

#[test]
fn tab_goes_through_the_views_on_the_same_card() {
    let (mut ui, mut editor) = open(plan("around"));
    let _ = ui.map_command(SELECT_RIGHT, &mut editor);
    let (layout, card) = shown(&mut ui, &editor);
    assert_eq!(layout, FlowLayout::Around);
    let board = tab(&mut ui, &mut editor);
    assert_eq!(board, (FlowLayout::Columns, card.clone()));
    let timeline = tab(&mut ui, &mut editor);
    assert_eq!(timeline, (FlowLayout::Stages, card.clone()));
    let map = tab(&mut ui, &mut editor);
    assert_eq!(map, (FlowLayout::Around, card.clone()));
    let _ = ui.map_command(PREV_FILTER, &mut editor);
    assert_eq!(shown(&mut ui, &editor), (FlowLayout::Stages, card));
}

#[test]
fn m_goes_to_the_chat_from_every_view() {
    let (mut ui, mut editor) = open(plan("around"));
    for _ in 0..3 {
        let said = ui.map_command(TOGGLE_MAP, &mut editor);
        assert_eq!(said.as_deref(), Some("No chat open yet"));
        let _ = tab(&mut ui, &mut editor);
    }
}

#[test]
fn b_is_free_for_the_cards() {
    let (mut ui, mut editor) = open(plan("around"));
    let _ = ui.map_command(SELECT_RIGHT, &mut editor);
    assert!(ui.card_key(KeyPress::char('b'), &editor, &registry()));
    let sent = ui.flows.take_outgoing();
    assert!(matches!(&sent[..], [FlowOutgoing::Action { params, .. }] if params.action == "block"));
}

#[test]
fn with_one_view_tab_changes_nothing() {
    let mut params = plan("columns");
    let fields = params.as_object_mut().unwrap();
    let _ = (fields.remove("edges"), fields.remove("stages"));
    let (mut ui, mut editor) = open(params);
    let before = shown(&mut ui, &editor);
    assert_eq!(tab(&mut ui, &mut editor), before);
}

#[test]
fn ctrl_n_goes_to_the_card_that_waits() {
    let (mut ui, mut editor) = open(plan("columns"));
    assert_eq!(ui.map_command(NEXT_WAITING, &mut editor), None);
    assert_eq!(shown(&mut ui, &editor), (FlowLayout::Columns, "T3".into()));
    let mut params = plan("columns");
    params["nodes"].as_array_mut().unwrap().pop();
    params["edges"].as_array_mut().unwrap().pop();
    let (mut ui, mut editor) = open(params);
    let said = ui.map_command(NEXT_WAITING, &mut editor);
    assert_eq!(said.as_deref(), Some("Nothing here waits for you"));
}

#[test]
fn a_click_picks_a_view_or_a_card() {
    let (mut ui, editor) = open(plan("around"));
    let area = map_area(&editor);
    let (top, end) = (area.row, area.col + area.width);
    // The names end before the key: ` Map   Board   Timeline  Tab `.
    assert!(ui.maps.click(&mut ui.flows, &editor, (end - 20, top)));
    assert_eq!(shown(&mut ui, &editor), (FlowLayout::Columns, "T2".into()));
    // The second column, under the headings.
    assert!(ui.maps.click(&mut ui.flows, &editor, (40, top + 6)));
    assert_eq!(shown(&mut ui, &editor).1, "T1");
    assert!(ui.maps.click(&mut ui.flows, &editor, (end - 26, top)));
    assert_eq!(shown(&mut ui, &editor), (FlowLayout::Around, "T1".into()));
    assert!(ui.maps.click(&mut ui.flows, &editor, (end - 10, top)));
    assert_eq!(shown(&mut ui, &editor), (FlowLayout::Stages, "T1".into()));
}
