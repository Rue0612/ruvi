use ruvi_core::editor::{EditorState, TabId};

use super::*;
use crate::external_plugins::{PendingItem, PendingTarget};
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
            target: PendingTarget::Block {
                tab: TabId(tab.0),
                block: 1,
            },
            kind: "question".to_owned(),
            text: "Which crate?".to_owned(),
            place: "demo".to_owned(),
            on_map: false,
        }]);
    let mut grid = CellGrid::new(80, 24);
    draw_layers(Some(&ui), &plugins, &editor, &mut grid, &UiTheme::default());
    let screen: String = (0..24).map(|r| grid.row_text(r) + "\n").collect();
    assert!(screen.contains("Which crate?"), "{screen}");
}
