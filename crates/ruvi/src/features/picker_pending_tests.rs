use ruvi_core::editor::{EditorState, TabId};
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, KeymapRegistry};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::*;
use crate::external_plugins::PendingItem;
use crate::plugin::PluginHost;

fn item(tab: u64, block: u64, kind: &'static str, text: &str) -> PendingItem {
    PendingItem {
        tab: TabId(tab),
        block,
        kind,
        text: text.to_owned(),
        chat: "demo-1".to_owned(),
    }
}

fn open_with(items: Vec<PendingItem>) -> PluginHost {
    let mut host = PluginHost::new();
    host.register(plugin_spec(std::env::temp_dir(), false, Hooks::default()));
    assert!(host.load(PLUGIN_NAME));
    host.get_mut::<Picker>().unwrap().open_pending(items);
    host
}

fn open() -> PluginHost {
    open_with(vec![
        item(2, 7, "review", "2 files to review"),
        item(2, 9, "question", "Which crate?"),
    ])
}

fn key(host: &mut PluginHost, key: KeyPress) -> Vec<HostRequest> {
    host.handle_key(key, &EditorState::new(), &KeymapRegistry::new(), (100, 30))
        .expect("picker has focus")
}

#[test]
fn enter_asks_to_open_the_selected_item_and_closes() {
    let mut host = open();
    key(&mut host, KeyPress::ctrl('n'));
    let reqs = key(&mut host, KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    let block = HostRequest::OpenPending {
        tab: TabId(2),
        block: 9,
    };
    assert_eq!(reqs, [block]);
    assert!(!host.has_focus());
}

#[test]
fn typing_filters_by_kind_and_text() {
    let mut host = open();
    for c in "quest".chars() {
        key(&mut host, KeyPress::char(c));
    }
    let reqs = key(&mut host, KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(
        reqs[..],
        [HostRequest::OpenPending { block: 9, .. }]
    ));
}

#[test]
fn rows_show_the_kind_the_text_and_the_chat() {
    let host = open();
    let mut grid = CellGrid::new(100, 30);
    host.render(&mut grid, &UiTheme::default());
    let screen: String = (0..30).map(|r| grid.row_text(r) + "\n").collect();
    assert!(screen.contains(" Pending "), "{screen}");
    assert!(
        screen.contains("review        2 files to review"),
        "{screen}"
    );
    assert!(screen.contains("demo-1"), "{screen}");
    assert!(
        screen.contains("Enter open · Ctrl-n/p move · Ctrl-u/w clear · Esc close"),
        "{screen}"
    );
}

#[test]
fn empty_pending_list_and_zero_matches_show_muted_messages() {
    let host = open_with(Vec::new());
    let mut grid = CellGrid::new(100, 30);
    host.render(&mut grid, &UiTheme::default());
    let screen: String = (0..30).map(|r| grid.row_text(r) + "\n").collect();
    assert!(screen.contains("No pending items"), "{screen}");

    let mut host = open();
    for c in "zzzz".chars() {
        key(&mut host, KeyPress::char(c));
    }
    let mut grid = CellGrid::new(100, 30);
    host.render(&mut grid, &UiTheme::default());
    let screen: String = (0..30).map(|r| grid.row_text(r) + "\n").collect();
    assert!(screen.contains("No matches for \"zzzz\""), "{screen}");
}
