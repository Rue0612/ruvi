use ruvi_core::editor::{MemoryClipboard, WindowOptions};
use ruvi_core::registers::RegisterName;
use ruvi_modal::ModalEngine;
use ruvi_modal::keymap_spec::{BindEnv, register_defaults};
use ruvi_protocols::plugin::{self as wire, ChatAppendParams, ChatBlock, TabRef, UiFlowOpenParams};
use serde_json::json;

use super::super::flow::FlowOutgoing;
use super::super::map_actions::SELECT_UP;
use super::*;

fn registry() -> ModalEngine {
    let mut modal = ModalEngine::new();
    let env = BindEnv {
        popup: &|_| None,
        is_command: None,
    };
    register_defaults(modal.registry_mut(), chat::KEYS, &env);
    register_defaults(modal.registry_mut(), map::KEYS, &env);
    modal
}

fn editor() -> EditorState {
    EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()))
}

/// Each item as `group/label key`.
fn listed(offer: &Offer) -> Vec<String> {
    let groups = offer.groups.iter();
    groups
        .flat_map(|(name, items)| {
            let name = name.as_deref().unwrap_or("");
            let item = move |o: &Offered| format!("{name}/{} {}", o.label, o.key);
            items.iter().map(item)
        })
        .collect()
}

fn taken(offer: &Offer, label: &str) -> MenuRun {
    let mut items = offer.groups.iter().flat_map(|(_, items)| items);
    items.find(|o| o.label == label).unwrap().run.clone()
}

fn chat_tab() -> (PluginUi, EditorState) {
    let mut ui = PluginUi::default();
    let mut editor = editor();
    let _ = editor.compute_tab_layout(40, 20);
    let tab = editor.new_tab();
    ui.chats.open(&mut editor, tab, "harness", None);
    let _ = editor.compute_tab_layout(40, 20);
    let block = |id, text: &str| ChatBlock {
        subject: None,
        id,
        kind: wire::ChatBlockKind::Agent,
        text: text.to_owned(),
        task: None,
    };
    let params = ChatAppendParams {
        tab: TabRef(tab.0),
        blocks: vec![block(10, "first"), block(11, "second")],
    };
    ui.chats
        .append(&mut editor, "harness", params, &[])
        .unwrap();
    (ui, editor)
}

/// The screen row the chat of `editor` shows `text` on.
fn row_of(ui: &PluginUi, editor: &EditorState, text: &str) -> u16 {
    let mut grid = ruvi_tui::ui::CellGrid::new(40, 20);
    ui.chats
        .render(editor, &mut grid, &ruvi_tui::ui::UiTheme::default(), false);
    (0..20).find(|&r| grid.row_text(r).contains(text)).unwrap()
}

#[test]
fn a_message_is_selected_and_offers_what_the_keys_do() {
    let (mut ui, mut editor) = chat_tab();
    let modal = registry();
    let row = row_of(&ui, &editor, "first");
    let offer = ui
        .right_click_offer(&mut editor, modal.registry(), (row, 3))
        .unwrap();
    let listed = listed(&offer);
    assert_eq!(
        listed[..3],
        ["/Open message <CR>", "/Copy message yy", "/Mark to reply v"]
    );
    assert!(listed.contains(&"Chat/Write a message i".to_owned()));
    assert!(
        !listed.iter().any(|item| item.contains("Show on map")),
        "no card"
    );
    let copy = taken(&offer, "Copy message");
    assert_eq!(ui.run_right_click(&copy, offer.tab, &mut editor), None);
    assert_eq!(
        editor
            .read_register_with(RegisterName::Unnamed, None, None, None)
            .unwrap()
            .text,
        "first\n"
    );
}

#[test]
fn a_marked_message_offers_to_unmark_it() {
    let (mut ui, mut editor) = chat_tab();
    let modal = registry();
    let at = (row_of(&ui, &editor, "second"), 3);
    let offer = ui
        .right_click_offer(&mut editor, modal.registry(), at)
        .unwrap();
    let mark = taken(&offer, "Mark to reply");
    assert_eq!(ui.run_right_click(&mark, offer.tab, &mut editor), None);
    let offer = ui
        .right_click_offer(&mut editor, modal.registry(), at)
        .unwrap();
    assert!(listed(&offer).contains(&"/Unmark v".to_owned()));
}

#[test]
fn nothing_runs_once_another_tab_is_on_screen() {
    let (mut ui, mut editor) = chat_tab();
    let modal = registry();
    let at = (row_of(&ui, &editor, "first"), 3);
    let offer = ui
        .right_click_offer(&mut editor, modal.registry(), at)
        .unwrap();
    let write = taken(&offer, "Write a message");
    let _ = editor.new_tab();
    assert_eq!(ui.run_right_click(&write, offer.tab, &mut editor), None);
    assert!(!ui.docked.has_focus(offer.tab));
}

/// A project with no actions and one agent above it, with its map selected.
fn map_tab() -> (PluginUi, EditorState) {
    let params = json!({ "layout": "around", "nodes": [
        { "id": "p", "title": "ruvi", "card": { "label": "PROJECT" } },
        { "id": "a", "title": "claude-6", "card": { "label": "AGENT" }, "actions": [
            { "id": "open", "label": "Open the chat" },
            { "id": "pause", "label": "Pause", "key": "p", "section": "Agent" },
            { "id": "steal", "label": "Steal", "key": "q", "section": "Agent" },
        ] },
    ], "edges": [{ "from": "p", "to": "a" }] });
    let params: UiFlowOpenParams = serde_json::from_value(params).unwrap();
    let mut editor = editor();
    let mut ui = PluginUi::default();
    let _ = ui.flows.handle_open("harness", params).unwrap();
    let _ = ui.sync_maps(&mut editor);
    editor.sync_visible_viewports(100, 28, |_, _| 0);
    (ui, editor)
}

/// The screen position of `text` on the map.
fn place_of(ui: &PluginUi, editor: &EditorState, text: &str) -> (u16, u16) {
    let mut grid = ruvi_tui::ui::CellGrid::new(100, 28);
    let theme = ruvi_tui::ui::UiTheme::default();
    ui.maps
        .render(&ui.flows, &ui.reviews, editor, &mut grid, &theme);
    let found = (0..28).find_map(|row| {
        let line = grid.row_text(row);
        let col = line.find(text).map(|at| line[..at].chars().count())?;
        Some((row, u16::try_from(col).unwrap()))
    });
    found.unwrap()
}

#[test]
fn a_card_offers_its_actions_then_the_maps() {
    let (mut ui, mut editor) = map_tab();
    let modal = registry();
    let at = place_of(&ui, &editor, "claude-6");
    let offer = ui
        .right_click_offer(&mut editor, modal.registry(), at)
        .unwrap();
    assert_eq!(
        listed(&offer),
        [
            "/Open the chat <CR>",
            "Agent/Pause p",
            // `q` is the map's, so the action has no key.
            "Agent/Steal ",
            "Map/Show the whole map gg",
            "Map/Go back q",
        ]
    );
    let pause = taken(&offer, "Pause");
    let _ = ui.map_command(SELECT_UP, &mut editor);
    assert_eq!(ui.run_right_click(&pause, offer.tab, &mut editor), None);
    let sent: Vec<_> = ui.flows.take_outgoing().into_iter().collect();
    assert!(matches!(
        &sent[..],
        [FlowOutgoing::Action { params, .. }] if params.node.as_deref() == Some("a") && params.action == "pause"
    ));
}

#[test]
fn an_empty_part_of_the_map_offers_only_the_maps_actions() {
    let (mut ui, mut editor) = map_tab();
    let modal = registry();
    let offer = ui
        .right_click_offer(&mut editor, modal.registry(), (1, 1))
        .unwrap();
    assert_eq!(
        listed(&offer),
        ["Map/Show the whole map gg", "Map/Go back q"]
    );
}

#[test]
fn a_key_offers_what_is_selected_in_the_chat() {
    let (mut ui, mut editor) = chat_tab();
    let modal = registry();
    let second = row_of(&ui, &editor, "second");
    let first = row_of(&ui, &editor, "first");
    let (offer, at) = ui.selection_offer(&mut editor, modal.registry()).unwrap();
    assert!(listed(&offer).contains(&"/Copy message yy".to_owned()));
    assert_eq!(at.0, second, "the last message is the one selected");
    let _ = ui.chat_command(chat::PREV_MESSAGE, &mut editor);
    let (_, at) = ui.selection_offer(&mut editor, modal.registry()).unwrap();
    assert_eq!(at.0, first);
}

#[test]
fn a_key_offers_what_is_selected_on_the_map() {
    let (mut ui, mut editor) = map_tab();
    let modal = registry();
    let clicked = place_of(&ui, &editor, "claude-6");
    let by_click = ui
        .right_click_offer(&mut editor, modal.registry(), clicked)
        .unwrap();
    let (offer, at) = ui.selection_offer(&mut editor, modal.registry()).unwrap();
    assert_eq!(listed(&offer), listed(&by_click));
    assert!(clicked.0 - at.0 <= 1, "{at:?}");
}

#[test]
fn a_key_offers_nothing_in_a_window() {
    let mut editor = editor();
    let offer = PluginUi::default().selection_offer(&mut editor, registry().registry());
    assert!(offer.is_none());
}
