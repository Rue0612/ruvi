//! A flow seen as a map and as a board, through the map's own commands, keys
//! and mouse.

use ruvi_core::flow::FlowLayout;
use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::{Value, json};

use super::super::flow::FlowOutgoing;
use super::super::map_actions::{BOARD, SELECT_DOWN, SELECT_RIGHT, TOGGLE_MAP};
use super::*;

/// Three tasks of a plan in three columns, one of them empty, opened as
/// `layout`. Each task has an action on `b`, the board's key.
fn plan(layout: &str) -> Value {
    let task = |id: &str, group: &str| {
        json!({ "id": id, "title": id, "group": group, "card": { "label": "TASK" },
            "actions": [{ "id": "block", "label": "block", "key": "b" }] })
    };
    json!({ "title": "Plan", "layout": layout,
        "columns": [{ "label": "Free" }, { "label": "Doing" }, { "label": "Done", "style": "ok" }],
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

fn press_b(ui: &mut PluginUi, editor: &EditorState) -> bool {
    ui.card_key(KeyPress::char('b'), editor, &registry())
}

#[test]
fn b_shows_the_board_and_m_the_map_on_the_same_card() {
    let (mut ui, mut editor) = open(plan("around"));
    let _ = ui.map_command(SELECT_RIGHT, &mut editor);
    let (layout, card) = shown(&mut ui, &editor);
    assert_eq!(layout, FlowLayout::Around);
    // The map's own key wins over the action of the card.
    assert!(!press_b(&mut ui, &editor));
    assert_eq!(ui.map_command(BOARD, &mut editor), None);
    assert_eq!(shown(&mut ui, &editor), (FlowLayout::Columns, card));
    assert_eq!(
        ui.map_command(BOARD, &mut editor),
        None,
        "it is one already"
    );
    let _ = ui.map_command(SELECT_DOWN, &mut editor);
    let (_, card) = shown(&mut ui, &editor);
    assert_eq!(ui.map_command(TOGGLE_MAP, &mut editor), None);
    assert_eq!(shown(&mut ui, &editor), (FlowLayout::Around, card));
    // On the map, `m` is still the way to the chat.
    let said = ui.map_command(TOGGLE_MAP, &mut editor);
    assert_eq!(said.as_deref(), Some("No chat open yet"));
}

#[test]
fn a_map_with_no_columns_keeps_b_for_its_cards() {
    let mut params = plan("around");
    params.as_object_mut().unwrap().remove("columns");
    let (mut ui, mut editor) = open(params);
    let _ = ui.map_command(SELECT_RIGHT, &mut editor);
    assert!(press_b(&mut ui, &editor));
    let sent = ui.flows.take_outgoing();
    assert!(matches!(&sent[..], [FlowOutgoing::Action { params, .. }] if params.action == "block"));
    let said = ui.map_command(BOARD, &mut editor);
    assert_eq!(said.as_deref(), Some("This map has no board"));
}

#[test]
fn a_board_with_no_map_goes_to_the_chat() {
    let mut params = plan("columns");
    params.as_object_mut().unwrap().remove("edges");
    let (mut ui, mut editor) = open(params);
    let said = ui.map_command(TOGGLE_MAP, &mut editor);
    assert_eq!(said.as_deref(), Some("No chat open yet"));
    assert_eq!(shown(&mut ui, &editor).0, FlowLayout::Columns);
}

#[test]
fn a_click_picks_a_view_or_a_card() {
    let (mut ui, editor) = open(plan("around"));
    let area = map_area(&editor);
    let (top, end) = (area.row, area.col + area.width);
    // The switch ends at the right edge: ` m Map  b Board `.
    assert!(ui.maps.click(&mut ui.flows, &editor, (end - 5, top)));
    assert_eq!(shown(&mut ui, &editor), (FlowLayout::Columns, "T2".into()));
    // The second column, under the headings.
    assert!(ui.maps.click(&mut ui.flows, &editor, (40, top + 6)));
    assert_eq!(shown(&mut ui, &editor).1, "T1");
    assert!(ui.maps.click(&mut ui.flows, &editor, (end - 12, top)));
    assert_eq!(shown(&mut ui, &editor), (FlowLayout::Around, "T1".into()));
}
