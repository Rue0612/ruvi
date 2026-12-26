use ruvi_core::editor::{EditorState, TabId};

use super::*;
use crate::external_plugins::PendingItem;
use crate::external_plugins::views::{self, PluginViews, ViewSizes};
use crate::features::picker::{self, Picker};

/// The pending list opens from the chat too, so it must show over it.
#[test]
fn the_picker_draws_over_the_chat() {
    let mut ui = PluginUi::default();
    let mut editor = EditorState::new();
    let _ = editor.compute_tab_layout(80, 24);
    let tab = editor.new_tab();
    ui.chats.open(&mut editor, tab, "harness", None);
    let _ = editor.compute_tab_layout(80, 24);
    let mut plugins = PluginHost::new();
    plugins.register(picker::plugin_spec(
        std::env::temp_dir(),
        false,
        picker::Hooks::default(),
    ));
    assert!(plugins.load(picker::PLUGIN_NAME));
    plugins
        .get_mut::<Picker>()
        .unwrap()
        .open_pending(vec![PendingItem {
            tab: TabId(tab.0),
            block: 1,
            kind: "question",
            text: "Which crate?".to_owned(),
            chat: "demo".to_owned(),
        }]);
    let mut grid = CellGrid::new(80, 24);
    draw_layers(Some(&ui), &plugins, &editor, &mut grid, &UiTheme::default());
    let screen: String = (0..24).map(|r| grid.row_text(r) + "\n").collect();
    assert!(screen.contains("Which crate?"), "{screen}");
}

/// A plugin opens a window from a card of its map, with the keyboard in it.
#[test]
fn a_plugins_window_draws_over_its_map() {
    let map = serde_json::json!({ "layout": "around", "nodes": [{
        "id": "a", "title": "claude-6", "card": { "label": "AGENT" } }] });
    let mut editor = EditorState::new();
    let mut ui = PluginUi::default();
    let map = serde_json::from_value(map).unwrap();
    ui.flows.handle_open("harness", map).unwrap();
    let _ = ui.sync_maps(&mut editor);
    editor.sync_visible_viewports(80, 24, |_, _| 0);
    let mut plugins = PluginHost::new();
    let sizes = ViewSizes::from(&crate::config::PluginHostConfig::default());
    plugins.register(views::plugin_spec(sizes));
    assert!(plugins.load(views::PLUGIN_NAME));
    let screen = |plugins: &PluginHost| -> String {
        let mut grid = CellGrid::new(80, 24);
        draw_layers(Some(&ui), plugins, &editor, &mut grid, &UiTheme::default());
        (0..24).map(|r| grid.row_text(r) + "\n").collect()
    };
    assert!(screen(&plugins).contains("claude-6"));
    let view = serde_json::json!({ "kind": "float", "title": "The plan", "width": 100,
        "height": 100, "lines": [[{ "text": "RULES FOR EVERY AGENT" }]] });
    let open = plugins.get_mut::<PluginViews>().unwrap();
    open.open("harness", serde_json::from_value(view).unwrap())
        .unwrap();
    let screen = screen(&plugins);
    assert!(screen.contains("RULES FOR EVERY AGENT"), "{screen}");
    assert!(!screen.contains("claude-6"), "{screen}");
}
