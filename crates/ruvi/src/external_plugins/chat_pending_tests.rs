use ruvi_core::editor::{EditorState, MemoryClipboard, TabId, WindowOptions};
use ruvi_protocols::plugin::{
    self as wire, ChatAppendParams, ChatBlock, ChatPendingParams, TabRef, methods,
};

use super::super::super::host_ui::PluginUi;

fn editor() -> EditorState {
    let editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let _ = editor.compute_tab_layout(40, 20);
    editor
}

/// A chat tab titled `title` with a review, a question and an answer.
fn chat(ui: &mut PluginUi, editor: &mut EditorState, title: &str) -> TabId {
    let tab = editor.new_tab();
    ui.chats.open(editor, tab, "harness", Some(title));
    let _ = editor.compute_tab_layout(40, 20);
    let block = |id, kind, text: &str| ChatBlock {
        id,
        kind,
        text: text.to_owned(),
    };
    let blocks = vec![
        block(1, wire::ChatBlockKind::Review, "1 file to review\nmore"),
        block(2, wire::ChatBlockKind::Question, "Which crate?"),
        block(3, wire::ChatBlockKind::Agent, "Done"),
    ];
    let params = ChatAppendParams {
        tab: TabRef(tab.0),
        blocks,
    };
    ui.chats.append(editor, "harness", params).unwrap();
    tab
}

fn pending(ui: &mut PluginUi, tab: TabId, blocks: &[u64]) -> bool {
    let params = ChatPendingParams {
        tab: TabRef(tab.0),
        blocks: blocks.to_vec(),
    };
    ui.chats.set_pending("harness", &params).is_ok()
}

#[test]
fn the_list_is_what_the_plugin_marked_in_tab_and_chat_order() {
    let (mut ui, mut editor) = (PluginUi::default(), editor());
    let first = chat(&mut ui, &mut editor, "demo-1");
    let second = chat(&mut ui, &mut editor, "demo-2");
    assert!(pending(&mut ui, second, &[2]));
    assert!(pending(&mut ui, first, &[2, 1]));
    assert_eq!(ui.chats.pending_count(), 3);
    let items = ui.chats.pending_items(&editor);
    let got: Vec<_> = items
        .iter()
        .map(|i| (i.tab, i.block, i.kind, i.text.as_str(), i.chat.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (first, 1, "review", "1 file to review", "demo-1"),
            (first, 2, "question", "Which crate?", "demo-1"),
            (second, 2, "question", "Which crate?", "demo-2"),
        ]
    );
}

#[test]
fn a_new_set_replaces_the_old_one_and_unknown_blocks_are_refused() {
    let (mut ui, mut editor) = (PluginUi::default(), editor());
    let tab = chat(&mut ui, &mut editor, "demo-1");
    assert!(pending(&mut ui, tab, &[1, 2]));
    assert!(!pending(&mut ui, tab, &[9]));
    assert_eq!(ui.chats.pending_count(), 2);
    assert!(pending(&mut ui, tab, &[]));
    assert_eq!(ui.chats.pending_count(), 0);
}

#[test]
fn another_plugin_cannot_mark_the_chat() {
    let (mut ui, mut editor) = (PluginUi::default(), editor());
    let tab = chat(&mut ui, &mut editor, "demo-1");
    let params = ChatPendingParams {
        tab: TabRef(tab.0),
        blocks: vec![1],
    };
    assert!(ui.chats.set_pending("other", &params).is_err());
}

#[test]
fn choosing_an_item_goes_to_its_tab_selects_it_and_opens_it() {
    let (mut ui, mut editor) = (PluginUi::default(), editor());
    let first = chat(&mut ui, &mut editor, "demo-1");
    let second = chat(&mut ui, &mut editor, "demo-2");
    assert_eq!(editor.active_tab_id(), second);
    ui.docked.set_focus(first, true);
    ui.chats.go_to(&mut editor, first, 2);
    assert_eq!(editor.active_tab_id(), first);
    assert_eq!(
        ui.chats.selected_text(&mut editor).as_deref(),
        Some("Which crate?")
    );
    let notices = ui.chats.take_outgoing();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].method, methods::CHAT_OPEN);
    assert_eq!(notices[0].params["block"], 2);
}
