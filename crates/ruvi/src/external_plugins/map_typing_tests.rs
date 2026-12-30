use ruvi_modal::{KeyCode, KeyModifiers};
use ruvi_protocols::plugin::{UiFlowOpenParams, UiFlowUpdateParams};
use ruvi_tui::ui::{CellGrid, UiTheme};
use serde_json::json;

use super::super::flow::FlowOutgoing;
use super::super::map_actions::ACTIONS;
use super::*;

/// A map with one card, whose second action asks for text.
fn one_card() -> (PluginUi, EditorState, u64) {
    let params = json!({ "layout": "around", "nodes": [{
        "id": "a", "title": "claude-6", "card": { "label": "AGENT" }, "actions": [
            { "id": "open", "label": "Open the chat" },
            { "id": "limit", "label": "Change its token limit", "key": "b",
              "input": true, "placeholder": "50k" },
        ] }] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let mut editor = EditorState::new();
    let mut ui = PluginUi::default();
    let (opened, _) = ui.flows.handle_open("harness", params).unwrap();
    let _ = ui.sync_maps(&mut editor);
    editor.sync_visible_viewports(100, 28, |_, _| 0);
    (ui, editor, opened.flow.0)
}

/// `one_card` with the text box open, from the card's menu.
fn typing() -> (PluginUi, EditorState, u64) {
    let (mut ui, mut editor, flow) = one_card();
    let _ = ui.map_command(ACTIONS, &mut editor);
    assert!(ui.menu_key(KeyPress::char('b'), &editor));
    assert!(ui.typing_here(&editor));
    (ui, editor, flow)
}

fn press(ui: &mut PluginUi, editor: &EditorState, code: KeyCode) -> bool {
    let key = KeyPress {
        code,
        ..KeyPress::char('a')
    };
    ui.typing_key(key, editor)
}

fn write(ui: &mut PluginUi, editor: &EditorState, text: &str) {
    for ch in text.chars() {
        assert!(press(ui, editor, KeyCode::Char(ch)));
    }
}

/// The node, action and text of each action sent to the plugin.
fn sent(ui: &mut PluginUi) -> Vec<(String, String, Option<String>)> {
    let sent = ui.flows.take_outgoing().into_iter();
    sent.filter_map(|out| match out {
        FlowOutgoing::Action { params, .. } => {
            Some((params.node.unwrap(), params.action, params.text))
        }
        FlowOutgoing::Closed { .. } => None,
    })
    .collect()
}

#[test]
fn an_action_that_asks_for_text_sends_what_was_typed() {
    let (mut ui, editor, _) = typing();
    assert_eq!(sent(&mut ui), []);
    write(&mut ui, &editor, "q8");
    assert!(press(&mut ui, &editor, KeyCode::Backspace));
    write(&mut ui, &editor, "0k");
    assert!(press(&mut ui, &editor, KeyCode::Enter));
    let text = Some("q0k".to_owned());
    assert_eq!(sent(&mut ui), [("a".into(), "limit".into(), text)]);
    assert!(!ui.typing_here(&editor));
}

#[test]
fn nothing_typed_sends_nothing_and_escape_closes() {
    let (mut ui, editor, _) = typing();
    assert!(press(&mut ui, &editor, KeyCode::Enter));
    assert!(ui.typing_here(&editor));
    write(&mut ui, &editor, "80k");
    assert!(press(&mut ui, &editor, KeyCode::Esc));
    assert!(!ui.typing_here(&editor));
    assert_eq!(sent(&mut ui), []);
    assert!(!press(&mut ui, &editor, KeyCode::Char('x')));
}

#[test]
fn a_paste_goes_to_the_box_on_one_line() {
    let (mut ui, editor, _) = typing();
    assert!(ui.typing_paste("stop\nand wait\n", &editor));
    let line_break = KeyPress {
        modifiers: KeyModifiers::CTRL,
        ..KeyPress::char('j')
    };
    assert!(ui.typing_key(line_break, &editor));
    assert!(press(&mut ui, &editor, KeyCode::Enter));
    assert_eq!(sent(&mut ui)[0].2.as_deref(), Some("stop and wait"));
    assert!(!ui.typing_paste("more", &editor));
}

/// The plugin updates the map while the user types: the text stays and goes
/// to the card it was written for, and closes with it.
#[test]
fn an_update_keeps_the_text_until_the_card_is_gone() {
    let (mut ui, editor, flow) = typing();
    write(&mut ui, &editor, "80k");
    let update = |ui: &mut PluginUi, change: serde_json::Value| {
        let params: UiFlowUpdateParams = serde_json::from_value(change).unwrap();
        let _ = ui.flows.handle_update("harness", params).unwrap();
    };
    let node = |id: &str| json!({ "id": id, "title": id, "card": { "label": "AGENT" } });
    let other = json!({ "flow": flow, "upsertNodes": [node("b")], "active": "b" });
    update(&mut ui, other);
    assert!(ui.typing_here(&editor));
    assert!(press(&mut ui, &editor, KeyCode::Enter));
    assert_eq!(sent(&mut ui)[0].0, "a");

    let (mut ui, editor, flow) = typing();
    update(&mut ui, json!({ "flow": flow, "upsertNodes": [node("b")] }));
    update(&mut ui, json!({ "flow": flow, "removeNodes": ["a"] }));
    assert!(!press(&mut ui, &editor, KeyCode::Enter));
}

#[test]
fn the_box_shows_under_its_card_with_its_own_keys() {
    let (mut ui, editor, _) = typing();
    let screen = |ui: &PluginUi| {
        let mut grid = CellGrid::new(100, 28);
        let theme = UiTheme::default();
        ui.maps
            .render(&ui.flows, &ui.reviews, &editor, &mut grid, &theme);
        let rows: Vec<_> = (0..28).map(|r| grid.row_text(r)).collect();
        (rows.join("\n"), grid.cursor_pos())
    };
    let (text, cursor) = screen(&ui);
    for part in [
        "claude-6 · Change its token limit",
        "\u{258e}  50k",
        "Enter send   Esc cancel",
    ] {
        assert!(text.contains(part), "{part:?} in\n{text}");
    }
    assert!(cursor.is_some());
    write(&mut ui, &editor, "80k");
    let (text, _) = screen(&ui);
    assert!(text.contains("\u{258e}  80k"), "{text}");
}
