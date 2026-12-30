//! Tests of what a plugin offers to do with a whole map.

use ruvi_core::layout::Rect;
use ruvi_core::review::{ReviewFile, ReviewSession};
use ruvi_modal::ModalEngine;
use ruvi_modal::keymap_spec::{BindEnv, register_defaults};
use ruvi_protocols::plugin::{UiFlowOpenParams, UiFlowUpdateParams};
use ruvi_tui::ui::{CellGrid, UiTheme};
use serde_json::{Value, json};

use super::super::flow::FlowOutgoing;
use super::super::map_actions::{ENTER, KEYS, NEXT_NODE};
use super::super::map_review;
use super::*;

const COLS: u16 = 100;
const ROWS: u16 = 28;

fn modal() -> ModalEngine {
    let mut modal = ModalEngine::new();
    let env = BindEnv {
        popup: &|_| None,
        is_command: None,
    };
    register_defaults(modal.registry_mut(), KEYS, &env);
    register_defaults(modal.registry_mut(), map_review::KEYS, &env);
    modal
}

fn actions() -> Value {
    json!([
        { "id": "tests", "label": "Test the tests", "hint": "test the tests", "key": "t" },
        { "id": "find", "label": "Find problems with another AI", "hint": "find problems", "key": "f" },
        // `y` accepts, so it is never a plugin's.
        { "id": "steal", "label": "Steal", "key": "y" },
    ])
}

/// The map of a review with `actions`, in its tab.
fn map_with(actions: &Value) -> (PluginUi, EditorState, u64) {
    let params = json!({ "mode": "map", "title": "Walkthrough", "actions": actions, "nodes": [
        { "id": "all", "title": "Walkthrough" },
        { "id": "one", "title": "count_words", "body": "Why.",
          "target": { "kind": "review", "review": 1, "file": "lib.rs" } },
    ] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let mut editor = EditorState::new();
    let mut ui = PluginUi::default();
    let path = "lib.rs".into();
    let review = ui.reviews.store.insert(ReviewSession {
        plugin: "agent".to_owned(),
        files: vec![ReviewFile::from_texts(path, None, None, "a\n", "A\n")],
        ..ReviewSession::default()
    });
    ui.reviews.open_view(&mut editor, review);
    let flow = ui.flows.handle_open("agent", params).unwrap().0.flow.0;
    let _ = ui.sync_maps(&mut editor);
    let focus = serde_json::from_value(json!({ "review": review })).unwrap();
    ui.focus_review("agent", &focus, &mut editor).unwrap();
    editor.sync_visible_viewports(COLS, ROWS, |_, _| 0);
    (ui, editor, flow)
}

fn press(ui: &mut PluginUi, editor: &EditorState, ch: char) -> bool {
    ui.whole_map_key(KeyPress::char(ch), editor, modal().registry())
}

fn sent(ui: &mut PluginUi) -> Vec<(Option<String>, String)> {
    let sent = ui.flows.take_outgoing().into_iter();
    sent.filter_map(|out| match out {
        FlowOutgoing::Action { params, .. } => Some((params.node, params.action)),
        FlowOutgoing::Closed { .. } => None,
    })
    .collect()
}

/// The bar under the map.
fn bar(ui: &mut PluginUi, editor: &mut EditorState) -> String {
    editor.set_last_layout_area(Rect {
        row: 0,
        col: 0,
        width: COLS,
        height: ROWS,
    });
    ui.sync_card_keys(editor, modal().registry());
    let mut grid = CellGrid::new(COLS, ROWS + 1);
    let theme = UiTheme::default();
    ui.maps
        .render(&ui.flows, &ui.reviews, editor, &mut grid, &theme);
    grid.row_text(ROWS).trim().to_owned()
}

#[test]
fn a_key_runs_on_any_node_and_names_none() {
    let (mut ui, mut editor, _) = map_with(&actions());
    assert!(press(&mut ui, &editor, 't'));
    let _ = ui.map_command(NEXT_NODE, &mut editor);
    assert!(press(&mut ui, &editor, 'f'));
    let both = [(None, "tests".to_owned()), (None, "find".to_owned())];
    assert_eq!(sent(&mut ui), both);
    assert!(!press(&mut ui, &editor, 'w'), "nobody asked for it");
}

#[test]
fn the_maps_own_keys_and_those_over_code_are_never_a_plugins() {
    let (mut ui, mut editor, _) = map_with(&actions());
    assert!(!press(&mut ui, &editor, 'y'), "it accepts");
    let _ = ui.map_command(ENTER, &mut editor);
    assert!(ui.maps.code_in(editor.active_tab_id()).is_some());
    assert!(!press(&mut ui, &editor, 't'), "it moves in the code");
    assert_eq!(sent(&mut ui), []);
}

#[test]
fn the_bar_says_what_each_key_does_and_follows_an_update() {
    let (mut ui, mut editor, flow) = map_with(&actions());
    let shown = bar(&mut ui, &mut editor);
    let end = "Enter start the review  t test the tests  f find problems";
    assert!(shown.ends_with(end), "{shown}");
    let update: UiFlowUpdateParams = serde_json::from_value(json!({ "flow": flow, "actions": [
        { "id": "tests", "label": "Test the tests", "hint": "testing the tests…", "key": "t" },
    ] }))
    .unwrap();
    let _ = ui.flows.handle_update("agent", update).unwrap();
    let shown = bar(&mut ui, &mut editor);
    assert!(
        shown.ends_with("start the review  t testing the tests…"),
        "{shown}"
    );
}

#[test]
fn the_menu_has_them_under_the_review_with_no_key_that_is_taken() {
    let (mut ui, mut editor, flow) = map_with(&actions());
    let modal = modal();
    let offer = ui
        .right_click_offer(&mut editor, modal.registry(), (3, 95))
        .unwrap();
    let (name, items) = &offer.groups[0];
    assert_eq!(name.as_deref(), Some("Review"));
    let listed: Vec<_> = items
        .iter()
        .map(|o| format!("{} {}", o.key, o.label))
        .collect();
    let expected = [
        "t Test the tests",
        "f Find problems with another AI",
        " Steal",
    ];
    assert_eq!(listed, expected);
    let run = items[1].run.clone();
    assert_eq!(ui.run_right_click(&run, offer.tab, &mut editor), None);
    assert_eq!(sent(&mut ui), [(None, "find".to_owned())]);
    // What the plugin no longer offers doesn't run.
    let none = serde_json::from_value(json!({ "flow": flow, "actions": [] })).unwrap();
    let _ = ui.flows.handle_update("agent", none).unwrap();
    assert_eq!(ui.run_right_click(&run, offer.tab, &mut editor), None);
    assert_eq!(sent(&mut ui), []);
}
