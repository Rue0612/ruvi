use ruvi_modal::KeyCode;
use ruvi_protocols::plugin::{UiFlowOpenParams, UiFlowUpdateParams};
use ruvi_tui::ui::{CellGrid, UiTheme};
use serde_json::json;

use super::super::flow::FlowOutgoing;
use super::super::map_actions::{ACTIONS, SELECT_UP};
use super::*;

/// A project with no actions and one agent above it, with `actions`.
fn with_agent(actions: &serde_json::Value) -> (PluginUi, EditorState, u64) {
    let params = json!({ "layout": "around", "nodes": [
        { "id": "p", "title": "ruvi", "card": { "label": "PROJECT" } },
        { "id": "a", "title": "claude-6", "card": { "label": "AGENT" }, "actions": actions },
    ], "edges": [{ "from": "p", "to": "a" }] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let mut editor = EditorState::new();
    let mut ui = PluginUi::default();
    let (opened, _) = ui.flows.handle_open("harness", params).unwrap();
    let _ = ui.sync_maps(&mut editor);
    editor.sync_visible_viewports(100, 28, |_, _| 0);
    let _ = ui.map_command(SELECT_UP, &mut editor);
    (ui, editor, opened.flow.0)
}

fn usual() -> (PluginUi, EditorState, u64) {
    with_agent(&json!([
        { "id": "open", "label": "Open the chat" },
        { "id": "pause", "label": "Pause", "key": "p" },
        { "id": "stop", "label": "Stop", "key": "x" },
        { "id": "steal", "label": "Steal", "key": "j" },
    ]))
}

/// Gives `ui` the keys nobody changed.
fn sync_usual_keys(ui: &mut PluginUi, editor: &EditorState) {
    let mut registry = ruvi_modal::KeymapRegistry::new();
    let features = crate::keymaps::Features {
        file_tree: None,
        terminal: false,
    };
    crate::keymaps::register_feature_defaults(&mut registry, features);
    ui.sync_card_keys(editor, &registry);
}

fn sent(ui: &mut PluginUi) -> Vec<(String, String)> {
    let sent = ui.flows.take_outgoing().into_iter();
    sent.filter_map(|out| match out {
        FlowOutgoing::Action { params, .. } => Some((params.node.unwrap(), params.action)),
        FlowOutgoing::Closed { .. } => None,
    })
    .collect()
}

fn press(ui: &mut PluginUi, editor: &EditorState, code: KeyCode) -> bool {
    let key = KeyPress {
        code,
        ..KeyPress::char('a')
    };
    ui.menu_key(key, editor)
}

fn screen(ui: &PluginUi, editor: &EditorState) -> Vec<String> {
    let mut grid = CellGrid::new(100, 28);
    let theme = UiTheme::default();
    ui.maps
        .render(&ui.flows, &ui.reviews, editor, &mut grid, &theme);
    (0..28).map(|r| grid.row_text(r)).collect()
}

#[test]
fn enter_runs_the_selected_line_and_closes_the_menu() {
    let (mut ui, mut editor, _) = usual();
    assert!(!press(&mut ui, &editor, KeyCode::Enter), "no menu yet");
    assert_eq!(ui.map_command(ACTIONS, &mut editor), None);
    assert!(press(&mut ui, &editor, KeyCode::Char('j')));
    assert!(press(&mut ui, &editor, KeyCode::Enter));
    assert_eq!(sent(&mut ui), [("a".to_owned(), "pause".to_owned())]);
    assert!(!press(&mut ui, &editor, KeyCode::Enter), "closed");
}

#[test]
fn a_key_runs_its_line_and_every_other_key_stays_in_the_menu() {
    let (mut ui, mut editor, _) = usual();
    let _ = ui.map_command(ACTIONS, &mut editor);
    for key in [KeyCode::Char('z'), KeyCode::Char(':'), KeyCode::Left] {
        assert!(press(&mut ui, &editor, key), "{key:?}");
    }
    assert_eq!(sent(&mut ui), []);
    assert!(press(&mut ui, &editor, KeyCode::Char('x')));
    assert_eq!(sent(&mut ui), [("a".to_owned(), "stop".to_owned())]);
}

#[test]
fn escape_and_q_close_it_and_run_nothing() {
    for key in [KeyCode::Esc, KeyCode::Char('q')] {
        let (mut ui, mut editor, _) = usual();
        let _ = ui.map_command(ACTIONS, &mut editor);
        assert!(press(&mut ui, &editor, key));
        assert!(!press(&mut ui, &editor, key));
        assert_eq!(sent(&mut ui), []);
    }
}

#[test]
fn a_card_with_no_actions_says_so() {
    let (mut ui, mut editor, _) = with_agent(&json!([]));
    let told = ui.map_command(ACTIONS, &mut editor);
    assert_eq!(told.as_deref(), Some(NO_ACTIONS));
    assert!(!press(&mut ui, &editor, KeyCode::Enter));
}

/// The plugin changes the card while its menu is open: the key still means
/// what the screen said, or nothing.
#[test]
fn an_update_never_puts_another_action_under_the_key() {
    let (mut ui, mut editor, flow) = usual();
    let _ = ui.map_command(ACTIONS, &mut editor);
    let update = |ui: &mut PluginUi, change: serde_json::Value| {
        let mut params = json!({ "flow": flow });
        params
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let params: UiFlowUpdateParams = serde_json::from_value(params).unwrap();
        let _ = ui.flows.handle_update("harness", params).unwrap();
    };
    let other = json!([{ "id": "delete", "label": "Delete", "key": "x" }]);
    let card = json!({ "label": "AGENT" });
    let node = json!({ "id": "a", "title": "claude-6", "card": card, "actions": other });
    update(&mut ui, json!({ "upsertNodes": [node] }));
    assert!(press(&mut ui, &editor, KeyCode::Char('x')));
    assert_eq!(sent(&mut ui), []);
    let _ = ui.map_command(ACTIONS, &mut editor);
    update(&mut ui, json!({ "removeNodes": ["a"] }));
    assert!(
        !press(&mut ui, &editor, KeyCode::Char('x')),
        "its card is gone"
    );
}

#[test]
fn a_click_runs_a_line_and_one_outside_closes_the_menu() {
    let (mut ui, mut editor, _) = usual();
    let _ = ui.map_command(ACTIONS, &mut editor);
    let rows = screen(&ui, &editor);
    let row = rows.iter().position(|r| r.contains("Stop")).unwrap();
    let col = rows[row].chars().position(|c| c == 'S').unwrap();
    let at = (u16::try_from(col).unwrap(), u16::try_from(row).unwrap());
    assert!(ui.menu_click(&editor, at));
    assert_eq!(sent(&mut ui), [("a".to_owned(), "stop".to_owned())]);
    let _ = ui.map_command(ACTIONS, &mut editor);
    assert!(ui.menu_click(&editor, (1, 20)));
    assert!(!ui.menu_click(&editor, (1, 20)), "closed");
    assert_eq!(sent(&mut ui), []);
}

#[test]
fn the_last_row_folds_the_keys_that_do_not_fit_into_the_menus() {
    let many: Vec<_> = ('b'..='g')
        .map(|key| json!({ "id": key, "label": "A rather long label", "key": key }))
        .collect();
    let (mut ui, mut editor, _) = with_agent(&json!(many));
    sync_usual_keys(&mut ui, &editor);
    let keys = |ui: &PluginUi, editor: &EditorState| screen(ui, editor).join("\n");
    let shown = keys(&ui, &editor);
    assert!(shown.contains("hjkl move   a actions   q back"), "{shown}");
    let _ = ui.map_command(ACTIONS, &mut editor);
    let shown = keys(&ui, &editor);
    assert!(
        shown.contains("jk move   Enter choose   Esc close"),
        "{shown}"
    );
}

#[test]
fn enter_is_beside_no_line_where_it_opens_the_card() {
    let file = json!([{ "id": "file", "label": "open the file" }]);
    let params = json!({ "layout": "modules", "nodes": [
        { "id": "a", "title": "agent", "card": {}, "actions": file },
        { "id": "b", "title": "backend", "card": {}, "actions": file },
    ], "edges": [] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let mut editor = EditorState::new();
    let mut ui = PluginUi::default();
    ui.flows.handle_open("harness", params).unwrap();
    let _ = ui.sync_maps(&mut editor);
    editor.sync_visible_viewports(100, 28, |_, _| 0);
    sync_usual_keys(&mut ui, &editor);
    let line = |ui: &PluginUi, editor: &EditorState| {
        let mut rows = screen(ui, editor).into_iter();
        rows.find(|row| row.contains("open the file")).unwrap()
    };
    let _ = ui.map_command(ACTIONS, &mut editor);
    assert!(!line(&ui, &editor).contains("Enter"));
    assert!(press(&mut ui, &editor, KeyCode::Esc));
    let _ = ui.map_command(super::super::map_actions::ENTER, &mut editor);
    let _ = ui.map_command(ACTIONS, &mut editor);
    assert!(line(&ui, &editor).contains("Enter"));
}
