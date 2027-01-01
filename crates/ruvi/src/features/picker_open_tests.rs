use std::path::PathBuf;

use ruvi_core::editor::EditorState;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, KeymapRegistry};
use ruvi_tui::ui::{
    CellGrid, KeyModifiers as UiModifiers, MouseButton, MouseEvent, MouseKind, UiTheme,
};

use super::super::{Hooks, PLUGIN_NAME, plugin_spec};
use super::*;
use crate::config::PickerLayout;
use crate::keymaps::{Features, register_feature_defaults};
use crate::plugin::PluginHost;

fn tab(id: u64, label: &str, file: Option<&str>, unsaved: bool) -> OpenTab {
    OpenTab {
        id: TabId(id),
        label: label.to_owned(),
        file: file.map(PathBuf::from),
        unsaved,
    }
}

struct Rig {
    host: PluginHost,
    registry: KeymapRegistry,
}

impl Rig {
    fn new() -> Self {
        let mut host = PluginHost::new();
        host.register(plugin_spec(
            std::env::temp_dir(),
            false,
            PickerLayout::default(),
            Hooks::default(),
        ));
        assert!(host.load(PLUGIN_NAME));
        let picker = host.get_mut::<Picker>().unwrap();
        picker.open_tabs(vec![
            tab(1, "main.rs", Some("/work/src/main.rs"), true),
            tab(2, "Chat", None, false),
        ]);
        let mut registry = KeymapRegistry::new();
        let features = Features {
            file_tree: None,
            terminal: false,
        };
        register_feature_defaults(&mut registry, features);
        Self { host, registry }
    }

    fn key(&mut self, key: KeyPress) -> Vec<HostRequest> {
        self.host
            .handle_key(key, &EditorState::new(), &self.registry, (100, 30))
            .expect("the list has focus")
    }

    fn press(&mut self, code: KeyCode) -> Vec<HostRequest> {
        self.key(KeyPress::new(code, KeyModifiers::NONE))
    }

    fn screen(&self) -> String {
        let mut grid = CellGrid::new(100, 30);
        self.host.render(&mut grid, &UiTheme::default());
        (0..30).map(|row| grid.row_text(row) + "\n").collect()
    }

    fn click(&mut self, button: MouseButton, row: u16, column: u16) -> Vec<HostRequest> {
        let mouse = MouseEvent {
            kind: MouseKind::Down(button),
            row,
            column,
            modifiers: UiModifiers::NONE,
        };
        self.host
            .handle_mouse(mouse, &EditorState::new(), &self.registry, (100, 30))
            .expect("the list has focus")
            .1
    }

    /// The screen row and column where `text` is drawn.
    fn find(&self, text: &str) -> (u16, u16) {
        let screen = self.screen();
        let (row, line) = screen
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains(text))
            .expect("shown");
        let column = line[..line.find(text).unwrap()].chars().count();
        (row.try_into().unwrap(), column.try_into().unwrap())
    }
}

fn close(tab: u64, save: bool) -> HostRequest {
    HostRequest::CloseTab {
        tab: TabId(tab),
        save,
    }
}

#[test]
fn every_tab_is_listed_with_its_unsaved_mark() {
    let screen = Rig::new().screen();
    assert!(screen.contains("/work/src/main.rs ●"), "{screen}");
    assert!(screen.contains("Chat"), "{screen}");
}

#[test]
fn keys_act_on_the_row_instead_of_typing() {
    let mut rig = Rig::new();
    assert_eq!(rig.press(KeyCode::Char('d')), [close(1, false)]);
    assert_eq!(rig.press(KeyCode::Char('j')), []);
    assert_eq!(rig.press(KeyCode::Char('x')), [close(2, true)]);
    assert_eq!(rig.press(KeyCode::Enter), [HostRequest::GoToTab(TabId(2))]);
}

#[test]
fn slash_searches_and_escape_goes_back_to_choosing() {
    let mut rig = Rig::new();
    rig.press(KeyCode::Char('/'));
    for c in "Chd".chars() {
        assert_eq!(rig.press(KeyCode::Char(c)), []);
    }
    rig.press(KeyCode::Backspace);
    rig.press(KeyCode::Esc);
    assert_eq!(rig.press(KeyCode::Char('d')), [close(2, false)]);
    rig.press(KeyCode::Esc);
    assert!(!rig.host.has_focus());
}

#[test]
fn a_right_click_opens_the_menu_of_that_row() {
    let mut rig = Rig::new();
    let (row, column) = rig.find("Chat");
    assert_eq!(rig.click(MouseButton::Right, row, column), []);
    let (row, column) = rig.find("Save and close");
    assert_eq!(rig.click(MouseButton::Left, row, column), [close(2, true)]);
}

#[test]
fn a_key_opens_the_menu_of_the_selected_row() {
    let mut rig = Rig::new();
    let (row, _) = rig.find("Chat");
    rig.press(KeyCode::Char('j'));
    assert_eq!(rig.press(KeyCode::Char('m')), []);
    assert_eq!(rig.find("Go to tab").0, row + 1);
    assert_eq!(rig.press(KeyCode::Char('d')), [close(2, false)]);
}

#[test]
fn the_menu_takes_the_keys_and_escape_closes_only_it() {
    let mut rig = Rig::new();
    let (row, column) = rig.find("main.rs");
    rig.click(MouseButton::Right, row, column);
    rig.press(KeyCode::Esc);
    assert!(rig.host.has_focus());
    assert!(!rig.screen().contains("Save and close "));
    rig.click(MouseButton::Right, row, column);
    rig.press(KeyCode::Char('j'));
    rig.press(KeyCode::Char('j'));
    assert_eq!(rig.press(KeyCode::Enter), [close(1, false)]);
    let (row, column) = rig.find("main.rs");
    rig.click(MouseButton::Right, row, column);
    assert_eq!(rig.press(KeyCode::Char('x')), [close(1, true)]);
}

#[test]
fn degenerate_viewport_clears_picker_menu_instead_of_trapping_keys() {
    let mut rig = Rig::new();
    let (row, column) = rig.find("main.rs");

    // Declines to open on a sub-minimum viewport.
    let mouse = MouseEvent {
        kind: MouseKind::Down(MouseButton::Right),
        row,
        column,
        modifiers: UiModifiers::NONE,
    };
    rig.host
        .handle_mouse(mouse, &EditorState::new(), &rig.registry, (4, 10));
    assert!(!rig.screen().contains("Save and close"));

    // Opens normally, then clears automatically if viewport shrinks before a key.
    rig.click(MouseButton::Right, row, column);
    assert!(rig.screen().contains("Save and close"));
    let reqs = rig
        .host
        .handle_key(
            KeyPress::new(KeyCode::Char('d'), KeyModifiers::NONE),
            &EditorState::new(),
            &rig.registry,
            (4, 0),
        )
        .expect("picker still has focus");
    assert_eq!(reqs, [close(1, false)]);
    assert!(!rig.screen().contains("Save and close"));
}

#[test]
fn a_search_left_without_matches_gives_way_to_the_whole_list() {
    let mut rig = Rig::new();
    rig.press(KeyCode::Char('/'));
    for c in "Chat".chars() {
        rig.press(KeyCode::Char(c));
    }
    rig.press(KeyCode::Esc);
    let left = vec![tab(1, "main.rs", Some("/work/src/main.rs"), true)];
    rig.host
        .get_mut::<Picker>()
        .unwrap()
        .refresh_open_tabs(left);
    assert!(rig.screen().contains("/work/src/main.rs"));
}

#[test]
fn the_selected_tab_is_the_one_shown_behind() {
    let mut rig = Rig::new();
    let shown = |rig: &mut Rig| rig.host.get_mut::<Picker>().unwrap().peeked_tab();
    assert_eq!(shown(&mut rig), Some(TabId(1)));
    rig.press(KeyCode::Char('j'));
    assert_eq!(shown(&mut rig), Some(TabId(2)));
    rig.press(KeyCode::Esc);
    assert_eq!(shown(&mut rig), None);
}
