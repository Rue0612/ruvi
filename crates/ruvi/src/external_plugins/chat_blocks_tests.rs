use ruvi_core::editor::{MemoryClipboard, TabId, WindowOptions};
use ruvi_modal::KeymapRegistry;
use ruvi_protocols::plugin::{TabRef, methods};
use ruvi_tui::ui::chat_task::ChatTaskKeys;

use super::*;
use crate::external_plugins::chat_actions::{LAST_MESSAGE, OPEN_MAP, OPEN_MESSAGE};
use crate::external_plugins::host_ui::PluginUi;

const PLUGIN: &str = "agents";
const TASK: u64 = 7;

fn chat() -> (PluginUi, EditorState, TabId) {
    let mut ui = PluginUi::default();
    let mut editor =
        EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()));
    let tab = editor.new_tab();
    ui.chats.open(&mut editor, tab, PLUGIN, None);
    let _ = editor.compute_tab_layout(60, 20);
    (ui, editor, tab)
}

fn line(state: wire::ChatTaskState, note: &str) -> wire::ChatTask {
    wire::ChatTask {
        state,
        name: "a-4".to_owned(),
        note: note.to_owned(),
        open: "open its chat".to_owned(),
    }
}

fn append(
    ui: &mut PluginUi,
    editor: &mut EditorState,
    tab: TabId,
    kind: wire::ChatBlockKind,
    task: Option<wire::ChatTask>,
) -> Result<(), ResponseError> {
    let block = wire::ChatBlock {
        subject: None,
        id: TASK,
        kind,
        text: "Accents".to_owned(),
        task,
    };
    let params = wire::ChatAppendParams {
        tab: TabRef(tab.0),
        blocks: vec![block],
    };
    ui.chats.append(editor, PLUGIN, params, &[])
}

#[test]
fn only_a_task_has_the_line_of_one() {
    let (mut ui, mut editor, tab) = chat();
    let working = || Some(line(wire::ChatTaskState::Working, "working"));
    let mut add = |kind, task| append(&mut ui, &mut editor, tab, kind, task);
    assert!(add(wire::ChatBlockKind::Agent, working()).is_err());
    assert!(add(wire::ChatBlockKind::Subtask, None).is_err());
    let two_lines = line(wire::ChatTaskState::Working, "two\nlines");
    assert!(add(wire::ChatBlockKind::Subtask, Some(two_lines)).is_err());
    assert!(add(wire::ChatBlockKind::Subtask, working()).is_ok());
}

#[test]
fn an_update_changes_the_line_of_a_task() {
    let (mut ui, mut editor, tab) = chat();
    let working = line(wire::ChatTaskState::Working, "working");
    let kind = wire::ChatBlockKind::Subtask;
    append(&mut ui, &mut editor, tab, kind, Some(working)).unwrap();
    let mut update = |task| {
        let params = wire::ChatUpdateParams {
            tab: TabRef(tab.0),
            block: TASK,
            text: "Accents".to_owned(),
            task,
        };
        ui.chats.update(&mut editor, PLUGIN, params).unwrap();
        let task = &ui.chats.tabs[0].tasks[&TASK];
        (task.state, task.note.clone())
    };
    let done = Some(line(wire::ChatTaskState::Done, "review ready"));
    let shown = (ChatTaskState::Done, "review ready".to_owned());
    assert_eq!(update(done), shown);
    assert_eq!(update(None), shown, "a new title keeps the line");
}

#[test]
fn a_task_opens_and_names_itself_when_the_map_is_asked_for() {
    let (mut ui, mut editor, tab) = chat();
    let working = line(wire::ChatTaskState::Working, "working");
    let kind = wire::ChatBlockKind::Task;
    append(&mut ui, &mut editor, tab, kind, Some(working)).unwrap();
    assert_eq!(ui.chat_command(LAST_MESSAGE, &mut editor), None);
    assert_eq!(ui.chat_command(OPEN_MESSAGE, &mut editor), None);
    assert_eq!(ui.chat_command(OPEN_MAP, &mut editor), None);
    let sent = ui.chats.take_outgoing();
    let sent: Vec<_> = sent
        .iter()
        .map(|notice| (notice.method, notice.params["block"].as_u64()))
        .collect();
    assert_eq!(
        sent,
        [
            (methods::CHAT_OPEN, Some(TASK)),
            (methods::CHAT_MAP, Some(TASK))
        ]
    );
}

#[test]
fn the_keys_under_a_task_are_the_users() {
    let (mut ui, editor, _) = chat();
    let none = KeymapRegistry::new();
    ui.chats.sync_place_keys(&editor, &none);
    assert_eq!(ui.chats.task_keys, ChatTaskKeys::default());
    let mut defaults = KeymapRegistry::new();
    let features = crate::keymaps::Features {
        file_tree: None,
        terminal: false,
    };
    crate::keymaps::register_feature_defaults(&mut defaults, features);
    ui.chats.sync_place_keys(&editor, &defaults);
    let keys = &ui.chats.task_keys;
    assert_eq!(keys.open.as_deref(), Some("Enter"));
    assert_eq!(keys.map.as_deref(), Some("m"));
}

#[test]
fn only_a_message_of_the_user_has_a_subject() {
    let (mut ui, mut editor, tab) = chat();
    let mut add = |id, kind, label: &str| {
        let block = wire::ChatBlock {
            subject: Some(wire::ChatSubject {
                label: label.to_owned(),
                text: "Save faster".to_owned(),
            }),
            id,
            kind,
            text: "why?".to_owned(),
            task: None,
        };
        let params = wire::ChatAppendParams {
            tab: TabRef(tab.0),
            blocks: vec![block],
        };
        ui.chats.append(&mut editor, PLUGIN, params, &[])
    };
    add(1, wire::ChatBlockKind::User, "GOAL").unwrap();
    assert!(add(2, wire::ChatBlockKind::Agent, "GOAL").is_err());
    assert!(add(3, wire::ChatBlockKind::User, "NOT\nA WORD").is_err());
    assert!(add(4, wire::ChatBlockKind::User, "MUCH TOO LONG").is_err());
}
