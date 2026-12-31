use ruvi_core::editor::{EditorState, MemoryClipboard, TabId, WindowOptions};
use ruvi_protocols::plugin::{
    self as wire, ChatAppendParams, ChatBlock, ChatPendingParams, ChatPlaceParams, TabRef,
    UiPendingItem, UiPendingParams, methods,
};

use super::super::super::host_ui::PluginUi;
use super::PendingTarget;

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
        subject: None,
        id,
        kind,
        text: text.to_owned(),
        task: None,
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
    ui.chats.append(editor, "harness", params, &[]).unwrap();
    tab
}

fn pending(ui: &mut PluginUi, tab: TabId, blocks: &[u64]) -> bool {
    let params = ChatPendingParams {
        tab: TabRef(tab.0),
        blocks: blocks.to_vec(),
    };
    ui.chats.set_pending("harness", &params).is_ok()
}

const fn block(tab: TabId, block: u64) -> PendingTarget {
    PendingTarget::Block { tab, block }
}

/// Lists items `ids` outside the chats, or says why not.
fn list(ui: &mut PluginUi, ids: &[&str]) -> bool {
    let item = |id: &&str| UiPendingItem {
        id: (*id).to_owned(),
        kind: "plan".to_owned(),
        text: format!("Approve {id}"),
        place: "Team".to_owned(),
    };
    let items = ids.iter().map(item).collect();
    let set = ui.chats.set_items("harness", UiPendingParams { items });
    set.is_ok()
}

fn item(id: &str) -> PendingTarget {
    PendingTarget::Item {
        plugin: "harness".to_owned(),
        id: id.to_owned(),
    }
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
        .map(|i| {
            let kind = i.kind.as_str();
            (i.target.clone(), kind, i.text.as_str(), i.place.as_str())
        })
        .collect();
    assert_eq!(
        got,
        [
            (block(first, 1), "review", "1 file to review", "demo-1"),
            (block(first, 2), "question", "Which crate?", "demo-1"),
            (block(second, 2), "question", "Which crate?", "demo-2"),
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

#[test]
fn what_waits_outside_the_chats_comes_last_and_goes_with_its_plugin() {
    let (mut ui, mut editor) = (PluginUi::default(), editor());
    let tab = chat(&mut ui, &mut editor, "demo-1");
    assert!(list(&mut ui, &["a", "b"]));
    assert!(pending(&mut ui, tab, &[1]));
    assert_eq!(ui.chats.pending_count(), 3);
    let items = ui.chats.pending_items(&editor);
    let got: Vec<_> = items.iter().map(|i| i.target.clone()).collect();
    assert_eq!(got, [block(tab, 1), item("a"), item("b")]);
    assert_eq!(
        (items[1].kind.as_str(), items[1].place.as_str()),
        ("plan", "Team")
    );
    assert!(items[1].on_map && !items[0].on_map, "this chat has no card");

    assert!(
        !list(&mut ui, &["two\nlines"]),
        "refused, and the old set stays"
    );
    assert!(!list(&mut ui, &[""]));
    assert_eq!(ui.chats.pending_count(), 3);
    ui.chats.retain(&editor, &[]);
    assert_eq!(ui.chats.pending_count(), 0);
}

#[test]
fn an_item_is_opened_by_its_plugin_or_shown_on_its_map() {
    let (mut ui, mut editor) = (PluginUi::default(), editor());
    let tab = chat(&mut ui, &mut editor, "demo-1");
    for map in [false, true] {
        ui.go_to_pending(&mut editor, &item("a"), map);
        let notices = ui.chats.take_outgoing();
        assert_eq!(notices[0].method, methods::UI_PENDING_OPEN);
        assert_eq!(notices[0].params["id"], "a");
        assert_eq!(notices[0].params["map"] == true, map);
    }
    ui.go_to_pending(&mut editor, &block(tab, 1), true);
    let notices = ui.chats.take_outgoing();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].method, methods::CHAT_MAP);
    assert_eq!(notices[0].params["tab"], tab.0);
}

#[test]
fn next_follows_the_order_of_the_list_and_starts_again() {
    let (mut ui, mut editor) = (PluginUi::default(), editor());
    let first = chat(&mut ui, &mut editor, "demo-1");
    let second = chat(&mut ui, &mut editor, "demo-2");
    assert_eq!(ui.chats.next_pending(&mut editor), None);
    assert!(pending(&mut ui, first, &[1, 2]));
    assert!(pending(&mut ui, second, &[2]));
    assert!(ui.chats.select(&mut editor, first, 1));
    for (tab, id) in [(first, 2), (second, 2), (first, 1)] {
        let next = ui.chats.next_pending(&mut editor);
        assert_eq!(next, Some(block(tab, id)));
        assert!(ui.chats.select(&mut editor, tab, id));
    }
    // An answered one no longer waits, and next goes on from its place.
    assert!(pending(&mut ui, first, &[2]));
    assert_eq!(ui.chats.next_pending(&mut editor), Some(block(first, 2)));

    assert!(ui.chats.select(&mut editor, second, 2));
    assert!(list(&mut ui, &["a"]));
    assert_eq!(ui.chats.next_pending(&mut editor), Some(item("a")));
}

#[test]
fn a_named_chat_is_called_so_in_the_list() {
    let (mut ui, mut editor) = (PluginUi::default(), editor());
    let tab = chat(&mut ui, &mut editor, "demo-1");
    assert!(pending(&mut ui, tab, &[1]));
    let place = ChatPlaceParams {
        tab: TabRef(tab.0),
        trail: vec!["project".to_owned(), "team".to_owned()],
        name: "team › demo-1".to_owned(),
        map: None,
    };
    ui.chats.set_place("harness", place).unwrap();
    let items = ui.chats.pending_items(&editor);
    assert_eq!(items[0].place, "team › demo-1");
    assert!(items[0].on_map);
}
