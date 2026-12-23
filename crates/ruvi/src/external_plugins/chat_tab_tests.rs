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
    let (_, tab) = editor_with_chat(&mut chats);
    let blocks = vec![block(1, wire::ChatBlockKind::Agent, "Read")];
    chats
        .append(
            "harness",
            ChatAppendParams {
                tab,
                blocks: blocks.clone(),
            },
        )
        .unwrap();
    let other = chats.append("other", ChatAppendParams { tab, blocks });
    assert_eq!(other.unwrap_err().code, PERMISSION_DENIED);
    chats
        .write(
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
    let (_, tab) = editor_with_chat(&mut chats);
    let blocks = vec![
        block(1, wire::ChatBlockKind::User, "hi"),
        block(1, wire::ChatBlockKind::Agent, "dup"),
    ];
    assert!(
        chats
            .append("harness", ChatAppendParams { tab, blocks })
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
        .append("harness", ChatAppendParams { tab, blocks })
        .unwrap();
    assert!(chats.step(&editor, ChatStep::First));
    assert!(chats.step(&editor, ChatStep::Down));
    assert!(!chats.tabs[0].view.follow);
    let first = editor.tab_order()[0];
    let _ = editor.switch_tab(first);
    assert!(!chats.step(&editor, ChatStep::Down));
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
        .append("harness", ChatAppendParams { tab, blocks })
        .unwrap();
    assert!(ui.chats.step(&editor, ChatStep::First));
    let told = ui.chat_command(super::super::chat_actions::COPY_MESSAGE, &mut editor);
    assert_eq!(told.as_deref(), Some("3 lines yanked"));
    let entry = editor
        .read_register_with(RegisterName::Unnamed, None, None, None)
        .unwrap();
    assert_eq!(entry.text, "first\nsecond\nthird\n");
    assert_eq!(entry.kind, RegisterKind::Linewise);
}
