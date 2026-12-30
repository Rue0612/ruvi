//! A plugin's window over a home: it has the keyboard, not the text box or
//! the menu under it.

use ruvi_modal::ModalEngine;
use ruvi_protocols::plugin::{Span, View};
use ruvi_tui::ui::{CellGrid, UiTheme};

use super::*;
use crate::app::plugin_ui::{draw_layers, draw_tab, tab_key};
use crate::external_plugins::views::{self, PluginViews, ViewSizes};
use crate::plugin::PluginHost;

/// Windows of plugins, one of them open.
fn window() -> PluginHost {
    let mut windows = PluginHost::new();
    windows.register(views::plugin_spec(ViewSizes {
        float_width: 60,
        float_height: 70,
        panel_width: 40,
        panel_height: 40,
    }));
    assert!(windows.load(views::PLUGIN_NAME));
    let view = View {
        lines: vec![vec![Span {
            text: "A chat".to_owned(),
            ..Span::default()
        }]],
        list: true,
        ..View::default()
    };
    let views = windows.get_mut::<PluginViews>().unwrap();
    views.open(PLUGIN, view).unwrap();
    windows
}

/// Before, `j` and `d` were written in the box and `<CR>` sent them.
#[test]
fn keys_go_to_the_window_and_not_to_the_box() {
    let (mut r, windows, modal) = (rig(), window(), ModalEngine::new());
    let mut take =
        |windows: &PluginHost, key| tab_key(&mut r.ui, windows, key, &mut r.editor, &modal);
    assert!(!take(&windows, press('j')));
    assert!(!take(&windows, plain(KeyCode::Enter)));
    assert!(take(&PluginHost::new(), press('j')));
}

#[test]
fn keys_go_to_the_window_and_not_to_the_menu() {
    let (mut r, windows, modal) = (rig(), window(), ModalEngine::new());
    r.ui.docked.set_focus(TabId(r.tab.0), false);
    let key = press('m');
    assert!(!tab_key(&mut r.ui, &windows, key, &mut r.editor, &modal));
    assert!(r.ui.take_notices().is_empty());
    let none = PluginHost::new();
    assert!(tab_key(&mut r.ui, &none, key, &mut r.editor, &modal));
    assert_eq!(r.ui.take_notices().len(), 1);
}

/// The box's cursor would show through the window.
#[test]
fn the_cursor_of_the_box_is_hidden_under_the_window() {
    let r = rig();
    let _ = r.editor.compute_tab_layout(80, 24);
    let cursor = |windows: &PluginHost| {
        let mut grid = CellGrid::new(80, 24);
        let theme = UiTheme::default();
        draw_tab(&r.ui, &r.editor, &mut grid, &theme);
        draw_layers(Some(&r.ui), windows, &r.editor, &mut grid, &theme);
        grid.cursor_pos()
    };
    assert!(cursor(&PluginHost::new()).is_some());
    assert!(cursor(&window()).is_none());
}
