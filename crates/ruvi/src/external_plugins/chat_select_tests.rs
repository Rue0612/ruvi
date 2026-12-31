use ruvi_core::chat::ChatLayout;
use ruvi_core::editor::{EditorState, MemoryClipboard, WindowOptions};
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{self as wire, ChatAppendParams, ChatBlock, TabRef};

use super::super::super::chat_actions::{
    CLEAR_MARKS, INSERT, MARK_MESSAGE, OPEN_MESSAGE, PREV_MESSAGE,
};
use super::super::super::host_ui::PluginUi;
use super::super::ChatStep;
use super::*;

/// A chat of a user message, a review and an answer, on the first one.
fn chat() -> (PluginUi, EditorState, TabId) {
    let mut ui = PluginUi::default();
    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let _ = editor.compute_tab_layout(40, 20);
    let tab = editor.new_tab();
    ui.chats.open(&mut editor, tab, "harness", None);
    let _ = editor.compute_tab_layout(40, 20);
    let block = |id, kind, text: &str| ChatBlock {
        subject: None,
        id,
        kind,
        text: text.to_owned(),
        task: None,
    };
    let blocks = vec![
        block(10, wire::ChatBlockKind::User, "count words"),
        block(11, wire::ChatBlockKind::Review, "1 file to review"),
        block(12, wire::ChatBlockKind::Agent, "Done"),
    ];
    let params = ChatAppendParams {
        tab: TabRef(tab.0),
        blocks,
    };
    ui.chats
        .append(&mut editor, "harness", params, &[])
        .unwrap();
    assert!(ui.chats.step(&mut editor, ChatStep::First));
    (ui, editor, tab)
}

fn opened(ui: &mut PluginUi) -> Vec<u64> {
    let notices = ui.chats.take_outgoing();
    notices
        .iter()
        .map(|n| {
            assert_eq!(n.method, methods::CHAT_OPEN);
            n.params["block"].as_u64().unwrap()
        })
        .collect()
}

const ENTER: KeyPress = KeyPress {
    code: KeyCode::Enter,
    modifiers: KeyModifiers::NONE,
};

/// Docks the text box of `tab`, focused.
fn open_input(ui: &mut PluginUi, tab: TabId) {
    let params = wire::UiInputOpenParams {
        images: false,
        tab: TabRef(tab.0),
        prompt: None,
        placeholder: None,
        keys: Vec::new(),
    };
    let mut tabs = ruvi_core::tab_context::TabContextMap::default();
    tabs.insert(
        tab,
        ruvi_core::tab_context::TabContext {
            root: ".".into(),
            title: None,
            owner_plugin: Some("harness".into()),
        },
    );
    ui.docked.open("harness", params, &tabs).unwrap();
}

fn answer(ui: &mut PluginUi, editor: &mut EditorState, tab: TabId, id: u64, text: &str) {
    let params = ChatAppendParams {
        tab: TabRef(tab.0),
        blocks: vec![ChatBlock {
            subject: None,
            id,
            kind: wire::ChatBlockKind::Agent,
            text: text.to_owned(),
            task: None,
        }],
    };
    ui.chats.append(editor, "harness", params, &[]).unwrap();
}

/// The screen row of the chat that shows block `index`.
fn row_of(ui: &PluginUi, editor: &EditorState, index: usize) -> u16 {
    let chat = &ui.chats.tabs[0];
    let area = super::super::chat_area(editor);
    let layout = ChatLayout::new(chat.log.blocks(), area.width);
    let row = layout.starts[index] - chat.view.top;
    area.row + u16::try_from(row).unwrap()
}

#[test]
fn v_marks_and_unmarks_and_esc_clears() {
    let (mut ui, mut editor, _) = chat();
    assert_eq!(ui.chat_mode_label(&editor), None);
    ui.chat_command(MARK_MESSAGE, &mut editor);
    assert_eq!(ui.chat_mode_label(&editor), Some("VISUAL"));
    ui.chat_command(MARK_MESSAGE, &mut editor);
    assert_eq!(ui.chat_mode_label(&editor), None);
    ui.chat_command(MARK_MESSAGE, &mut editor);
    ui.chat_command(CLEAR_MARKS, &mut editor);
    assert_eq!(ui.chat_mode_label(&editor), None);
}

#[test]
fn a_sent_message_takes_the_marks_in_chat_order() {
    let (mut ui, mut editor, tab) = chat();
    assert!(ui.chats.step(&mut editor, ChatStep::Last));
    ui.chat_command(MARK_MESSAGE, &mut editor);
    assert!(ui.chats.step(&mut editor, ChatStep::First));
    ui.chat_command(MARK_MESSAGE, &mut editor);
    open_input(&mut ui, tab);
    assert_eq!(ui.chat_mode_label(&editor), Some("INSERT"));
    assert!(ui.input_key(ENTER, &mut editor, true));
    let sent = ui.docked.take_outgoing();
    assert_eq!(sent[0].params["marked"], serde_json::json!([10, 12]));
    assert!(!ui.chats.has_marks(&editor));

    ui.docked.set_focus(tab, false);
    ui.chat_command(INSERT, &mut editor);
    assert!(ui.docked.has_focus(tab));
}

#[test]
fn sending_goes_to_the_end_and_follows_the_answer() {
    for mark in [true, false] {
        let (mut ui, mut editor, tab) = chat();
        if mark {
            ui.chat_command(MARK_MESSAGE, &mut editor);
        }
        open_input(&mut ui, tab);
        assert!(ui.input_key(ENTER, &mut editor, true));
        let selected = ui.chats.selected_text(&mut editor);
        assert_eq!(selected.as_deref(), Some("Done"), "marked: {mark}");
        answer(&mut ui, &mut editor, tab, 13, "An answer");
        let selected = ui.chats.selected_text(&mut editor);
        assert_eq!(selected.as_deref(), Some("An answer"), "marked: {mark}");

        // Reading further up is not pulled down by what arrives later.
        ui.docked.set_focus(tab, false);
        ui.chat_command(PREV_MESSAGE, &mut editor);
        answer(&mut ui, &mut editor, tab, 14, "More");
        let selected = ui.chats.selected_text(&mut editor);
        assert_eq!(selected.as_deref(), Some("Done"), "marked: {mark}");
    }
}

#[test]
fn a_new_line_in_the_box_does_not_move_the_chat() {
    let (mut ui, mut editor, tab) = chat();
    open_input(&mut ui, tab);
    let newline = KeyPress::new(KeyCode::Enter, KeyModifiers::SHIFT);
    assert!(ui.input_key(newline, &mut editor, true));
    let selected = ui.chats.selected_text(&mut editor);
    assert_eq!(selected.as_deref(), Some("count words"));
}

#[test]
fn enter_opens_the_selected_message() {
    let (mut ui, mut editor, _) = chat();
    ui.chat_command(OPEN_MESSAGE, &mut editor);
    assert_eq!(opened(&mut ui), [10]);
}

#[test]
fn a_click_selects_and_one_on_a_review_opens_it() {
    let (mut ui, mut editor, _) = chat();
    let row = row_of(&ui, &editor, 2);
    assert!(ui.chat_click(&mut editor, (3, row)));
    assert_eq!(ui.chats.selected_text(&mut editor).as_deref(), Some("Done"));
    assert_eq!(opened(&mut ui), [0; 0]);
    let row = row_of(&ui, &editor, 1);
    assert!(ui.chat_click(&mut editor, (3, row)));
    assert_eq!(opened(&mut ui), [11]);
    assert!(!ui.chat_click(&mut editor, (3, 200)), "outside the chat");
}
