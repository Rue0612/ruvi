use std::fs;
use std::path::PathBuf;

use ruvi_modal::KeymapRegistry;
use ruvi_tui::ui::{CellGrid, KeyModifiers, MouseEvent, MouseKind, UiTheme};

use super::super::{Hooks, ListItem, PLUGIN_NAME, plugin_spec};
use super::*;
use crate::plugin::{HostRequest, PluginHost};

const SIZE: (u16, u16) = (100, 28);

struct Rig {
    dir: tempfile::TempDir,
    host: PluginHost,
    editor: EditorState,
}

impl Rig {
    fn new(layout: PickerLayout) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a", "b"] {
            let text: String = (1..=60).map(|n| format!("{name}{n}\n")).collect();
            fs::write(dir.path().join(name), text).unwrap();
        }
        let mut host = PluginHost::new();
        let root = dir.path().to_path_buf();
        host.register(plugin_spec(root, false, layout, Hooks::default()));
        host.load(PLUGIN_NAME);
        Self {
            dir,
            host,
            editor: EditorState::new(),
        }
    }

    fn picker(&mut self) -> &mut Picker {
        self.host.get_mut::<Picker>().unwrap()
    }

    fn settle(&mut self) {
        let now = Instant::now();
        let picker = self.host.get_mut::<Picker>().unwrap();
        picker.wait_for_idle();
        picker.tick(&self.editor, now);
        picker.preview.wait_read();
        picker.tick(&self.editor, now);
    }

    fn drawn(&self) -> String {
        let mut grid = CellGrid::new(SIZE.0, SIZE.1);
        self.host.render(&mut grid, &UiTheme::default());
        let rows: Vec<String> = (0..SIZE.1).map(|row| grid.row_text(row)).collect();
        rows.join("\n")
    }

    fn wheel(&mut self, column: u16) {
        let mouse = MouseEvent {
            kind: MouseKind::ScrollDown,
            column,
            row: 10,
            modifiers: KeyModifiers::NONE,
        };
        let keys = KeymapRegistry::new();
        self.host.handle_mouse(mouse, &self.editor, &keys, SIZE);
    }
}

#[test]
fn the_palette_reads_no_file() {
    let mut rig = Rig::new(PickerLayout::Palette);
    rig.picker().open();
    rig.settle();
    assert!(!rig.drawn().contains("a1"));
    assert!(rig.picker().preview_wait(Instant::now()).is_none());
}

#[test]
fn the_text_follows_the_selection_and_goes_with_the_list() {
    for layout in [PickerLayout::Side, PickerLayout::Stacked] {
        let mut rig = Rig::new(layout);
        rig.picker().open();
        rig.settle();
        assert!(rig.drawn().contains("1  a1"));
        rig.picker().move_selection(1);
        rig.settle();
        assert!(rig.drawn().contains("1  b1"));
        rig.picker().close();
        rig.settle();
        rig.picker().open();
        assert!(!rig.drawn().contains("  b1"));
    }
}

#[test]
fn the_wheel_moves_what_is_under_it() {
    let mut rig = Rig::new(PickerLayout::Side);
    rig.picker().open();
    rig.settle();
    rig.drawn();
    rig.wheel(80);
    assert_eq!(rig.picker().selected(), 0);
    assert!(rig.drawn().contains(" 4  a4"));
    assert!(!rig.drawn().contains(" 3  a3"));
    rig.wheel(10);
    assert_eq!(rig.picker().selected(), 1);
}

#[test]
fn a_text_search_shows_the_line_it_found() {
    let mut rig = Rig::new(PickerLayout::Side);
    rig.picker().open_word("a50".to_owned());
    rig.settle();
    assert!(rig.drawn().contains("50  a50"));
}

#[test]
fn keys_stay_a_palette_and_the_help_has_a_text() {
    let item = |request| ListItem {
        name: "scrolloff".to_owned(),
        about: String::new(),
        request,
    };
    let mut rig = Rig::new(PickerLayout::Side);
    let key = item(HostRequest::Message(String::new()));
    rig.picker()
        .open_list("picker.keymaps", "Keymaps", vec![key]);
    rig.settle();
    assert!(rig.drawn().contains("Keymaps  1"));
    let tag = item(HostRequest::Help("scrolloff".to_owned()));
    rig.picker().open_list("picker.help", "Help", vec![tag]);
    rig.settle();
    assert!(rig.drawn().contains("`scrolloff`"));
}

#[test]
fn a_recent_file_outside_the_project_is_not_read() {
    let mut rig = Rig::new(PickerLayout::Side);
    let other = tempfile::tempdir().unwrap();
    let outside: PathBuf = other.path().join("secret");
    fs::write(&outside, "secret text\n").unwrap();
    let inside = rig.dir.path().join("a");
    rig.picker().open_recent(vec![outside, inside]);
    rig.settle();
    assert!(!rig.drawn().contains("secret text"));
    assert!(rig.drawn().contains("outside the project"));
}

#[test]
fn what_an_entry_does_is_left_out_when_only_an_ellipsis_would_fit() {
    let item = |name: &str| ListItem {
        name: name.to_owned(),
        about: "what it does".to_owned(),
        request: HostRequest::Help("scrolloff".to_owned()),
    };
    let mut rig = Rig::new(PickerLayout::Side);
    let items = vec![item("scrolloff"), item(&"n".repeat(32))];
    rig.picker().open_list("picker.help", "Help", items);
    rig.settle();
    let drawn = rig.drawn();
    let row = drawn.lines().find(|line| line.contains("nnnn")).unwrap();
    assert!(!row.contains("wha"), "{row}");
    assert!(!row.contains("n  …"), "{row}");
}
