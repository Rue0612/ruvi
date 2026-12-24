use ruvi_core::editor::{EditorState, MemoryClipboard, WindowOptions};
use ruvi_protocols::plugin::{
    ChatAppendParams, ChatBlock, ChatUpdateParams, ChatWriteParams, TabRef,
};

use super::*;

fn editor_with_chat(chats: &mut ChatTabs) -> (EditorState, TabRef) {
    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let tab = editor.new_tab();
    chats.open(&mut editor, tab, "harness", Some("Chat demo-1"));
    (editor, TabRef(tab.0))
}

fn block(id: u64, kind: wire::ChatBlockKind, text: &str) -> ChatBlock {
    ChatBlock {
        id,
        kind,
        text: text.to_owned(),
    }
}

#[test]
fn the_chat_buffer_is_a_named_scratch_of_the_chat_filetype() {
    let mut chats = ChatTabs::default();
    let (editor, _) = editor_with_chat(&mut chats);
    let buffer = editor.active_buffer_id();
    assert!(editor.is_scratch(buffer));
    assert!(editor.is_view_buffer(buffer));
    assert_eq!(editor.unsaved_name(buffer), Some("Chat demo-1"));
    assert_eq!(editor.active_buffer().filetype(), Some(CHAT_FILETYPE));
    assert!(chats.here(&editor));
}

#[test]
fn only_the_owner_changes_its_chat() {
    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = vec![block(1, wire::ChatBlockKind::Agent, "Read")];
    chats
        .append(
            &mut editor,
            "harness",
            ChatAppendParams {
                tab,
                blocks: blocks.clone(),
            },
        )
        .unwrap();
    let other = chats.append(&mut editor, "other", ChatAppendParams { tab, blocks });
    assert_eq!(other.unwrap_err().code, PERMISSION_DENIED);
    chats
        .write(
            &mut editor,
            "harness",
            &ChatWriteParams {
                tab,
                block: 1,
                text: "ing".into(),
            },
        )
        .unwrap();
    chats
        .update(
            &mut editor,
            "harness",
            &ChatUpdateParams {
                tab,
                block: 1,
                text: "Done".into(),
            },
        )
        .unwrap();
    assert_eq!(chats.tabs[0].log.blocks()[0].text, "Done");
}

#[test]
fn a_bad_block_adds_none_of_the_batch() {
    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = vec![
        block(1, wire::ChatBlockKind::User, "hi"),
        block(1, wire::ChatBlockKind::Agent, "dup"),
    ];
    assert!(
        chats
            .append(&mut editor, "harness", ChatAppendParams { tab, blocks })
            .is_err()
    );
    assert_eq!(chats.tabs[0].log.blocks(), []);
}

#[test]
fn steps_move_only_in_a_chat_tab() {
    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = (1..=3)
        .map(|id| block(id, wire::ChatBlockKind::Agent, "line"))
        .collect();
    chats
        .append(&mut editor, "harness", ChatAppendParams { tab, blocks })
        .unwrap();
    assert!(chats.step(&mut editor, ChatStep::First));
    assert!(chats.step(&mut editor, ChatStep::Down));
    assert!(!chats.tabs[0].view.follow);
    let first = editor.tab_order()[0];
    let _ = editor.switch_tab(first);
    assert!(!chats.step(&mut editor, ChatStep::Down));
}

#[test]
fn yy_copies_the_selected_message_line_wise() {
    use ruvi_core::registers::{RegisterKind, RegisterName};

    let mut ui = super::super::host_ui::PluginUi::default();
    let (mut editor, tab) = editor_with_chat(&mut ui.chats);
    let blocks = vec![
        block(1, wire::ChatBlockKind::Agent, "first\nsecond\nthird"),
        block(2, wire::ChatBlockKind::Agent, "last"),
    ];
    ui.chats
        .append(&mut editor, "harness", ChatAppendParams { tab, blocks })
        .unwrap();
    assert!(ui.chats.step(&mut editor, ChatStep::First));
    let told = ui.chat_command(super::super::chat_actions::COPY_MESSAGE, &mut editor);
    assert_eq!(told.as_deref(), Some("3 lines yanked"));
    let entry = editor
        .read_register_with(RegisterName::Unnamed, None, None, None)
        .unwrap();
    assert_eq!(entry.text, "first\nsecond\nthird\n");
    assert_eq!(entry.kind, RegisterKind::Linewise);
}

#[test]
fn a_search_in_the_chat_buffer_selects_the_block_it_found() {
    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = vec![
        block(1, wire::ChatBlockKind::User, "count words"),
        block(2, wire::ChatBlockKind::Agent, "Reading src/lib.rs"),
        block(3, wire::ChatBlockKind::Agent, "Done"),
    ];
    chats
        .append(&mut editor, "harness", ChatAppendParams { tab, blocks })
        .unwrap();
    assert_eq!(editor.cursor().0, 33, "following: on the last block");
    editor.set_cursor(ruvi_core::coords::CharIdx(21));
    assert_eq!(
        chats.selected_text(&mut editor).as_deref(),
        Some("Reading src/lib.rs")
    );
    assert!(chats.step(&mut editor, ChatStep::Up));
    assert_eq!(editor.cursor().0, 0, "the cursor follows j and k");
}

#[test]
fn a_search_keeps_its_place_while_the_agent_writes() {
    use ruvi_core::coords::CharIdx;

    let mut chats = ChatTabs::default();
    let (mut editor, tab) = editor_with_chat(&mut chats);
    let blocks = vec![
        block(1, wire::ChatBlockKind::User, "count words"),
        block(2, wire::ChatBlockKind::Agent, "Reading"),
    ];
    chats
        .append(&mut editor, "harness", ChatAppendParams { tab, blocks })
        .unwrap();
    // A search lands on "words", in the first block.
    editor.set_cursor(CharIdx(6));
    chats
        .write(
            &mut editor,
            "harness",
            &ChatWriteParams {
                tab,
                block: 2,
                text: " src/lib.rs".into(),
            },
        )
        .unwrap();
    assert_eq!(editor.cursor(), CharIdx(6), "still on the match");
    assert_eq!(
        chats.selected_text(&mut editor).as_deref(),
        Some("count words")
    );
    assert_eq!(editor.cursor(), CharIdx(6), "yy does not move it");
}
