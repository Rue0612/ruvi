use crate::external_plugins::roots::Root;
use std::path::Path;

use ruvi_core::editor::{EditorState, TabId};
use ruvi_core::layout::Rect;
use ruvi_modal::keymap_spec::HOME_FILETYPE;
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    HomeCloseParams, HomeContent, HomeItem, HomeItemKind, InputRef, PERMISSION_DENIED,
    TabOpenParams, TabOpenResult, TabRef, UiInputOpenParams, UiInputRestoreParams, ViewKey,
    methods,
};
use ruvi_tui::ui::{CellGrid, UiTheme};
use serde_json::json;

use super::MAX_MENU_ITEMS;
use crate::external_plugins::PluginUi;
use crate::external_plugins::tabs::TabOpenScope;

const PLUGIN: &str = "harness";

fn open(
    ui: &mut PluginUi,
    editor: &mut EditorState,
    root: &Path,
    at_start: bool,
) -> Result<TabOpenResult, ResponseError> {
    let scope = TabOpenScope {
        plugin: PLUGIN,
        project_root: &Root::resolve(root),
        plugin_data_dir: &Root::resolve(root),
        can_access_worktrees: false,
    };
    let params = TabOpenParams {
        root: root.to_string_lossy().into_owned(),
        title: Some("Harness".into()),
        focus: true,
        transcript: false,
        chat: false,
        home: true,
        at_start,
    };
    ui.open_tab(editor, scope, &params)
}

fn item(key: &str, kind: HomeItemKind) -> HomeItem {
    HomeItem {
        key: key.into(),
        desc: format!("Item {key}"),
        kind,
        action: format!("do-{key}"),
        ..HomeItem::default()
    }
}

fn menu() -> HomeContent {
    HomeContent {
        menu: vec![
            item("n", HomeItemKind::Write),
            item("m", HomeItemKind::Action),
            item("p", HomeItemKind::Pending),
        ],
        ..HomeContent::default()
    }
}

fn input_params(tab: TabRef, keys: &[&str]) -> UiInputOpenParams {
    let key = |k: &&str| ViewKey {
        key: (*k).into(),
        action: format!("key-{k}"),
        desc: String::new(),
    };
    UiInputOpenParams {
        images: false,
        tab,
        prompt: None,
        placeholder: None,
        keys: keys.iter().map(key).collect(),
    }
}

struct Rig {
    ui: PluginUi,
    editor: EditorState,
    tab: TabRef,
    input: InputRef,
    root: tempfile::TempDir,
}

/// A home with a menu, its box and the focus in the box.
fn rig() -> Rig {
    let root = tempfile::tempdir().unwrap();
    let mut ui = PluginUi::default();
    let mut editor = EditorState::new();
    let tab = open(&mut ui, &mut editor, root.path(), false).unwrap().tab;
    ui.homes.update(PLUGIN, tab, menu()).unwrap();
    let params = input_params(tab, &["<Tab>", "<C-a>"]);
    let input = ui.open_input(&mut editor, PLUGIN, params).unwrap().input;
    Rig {
        ui,
        editor,
        tab,
        input,
        root,
    }
}

fn press(ch: char) -> KeyPress {
    KeyPress::new(KeyCode::Char(ch), KeyModifiers::default())
}

fn plain(code: KeyCode) -> KeyPress {
    KeyPress::new(code, KeyModifiers::default())
}

fn focused(r: &Rig) -> bool {
    r.ui.docked.has_focus(r.editor.active_tab_id())
}

#[test]
fn a_home_is_a_named_scratch_tab_with_its_box_inside() {
    let r = rig();
    let buffer = r.editor.active_buffer_id();
    assert!(r.editor.is_scratch(buffer));
    assert_eq!(r.editor.unsaved_name(buffer), Some("Harness"));
    assert_eq!(r.editor.active_buffer().filetype(), Some(HOME_FILETYPE));
    assert!(focused(&r));
    assert_eq!(r.ui.chat_mode_label(&r.editor), Some("INSERT"));
    assert_eq!(r.editor.tab_dock_rows(TabId(r.tab.0)), 0);
}

#[test]
fn asking_again_goes_to_the_same_home() {
    let mut r = rig();
    r.ui.docked.set_focus(TabId(r.tab.0), false);
    let _ = r.editor.new_tab();
    let count = r.editor.tab_count();
    let again = open(&mut r.ui, &mut r.editor, r.root.path(), false).unwrap();
    assert_eq!(again.tab, r.tab);
    assert_eq!(r.editor.tab_count(), count);
    assert_eq!(r.editor.active_tab_id().0, r.tab.0);
    assert!(focused(&r));
}

#[test]
fn only_the_owner_changes_and_closes_a_home() {
    let mut r = rig();
    let other = r.ui.homes.update("other", r.tab, menu());
    assert_eq!(other.unwrap_err().code, PERMISSION_DENIED);
    let params = HomeCloseParams { tab: r.tab };
    let other = r.ui.close_home(&mut r.editor, "other", params);
    assert_eq!(other.unwrap_err().code, PERMISSION_DENIED);
    r.ui.close_home(&mut r.editor, PLUGIN, params).unwrap();
    assert!(!r.editor.tabs().contains_key(&TabId(r.tab.0)));
}

#[test]
fn a_bad_menu_changes_nothing() {
    let mut r = rig();
    let mut long = menu();
    long.menu = vec![item("x", HomeItemKind::Action); MAX_MENU_ITEMS + 1];
    assert!(r.ui.homes.update(PLUGIN, r.tab, long).is_err());
    let mut two_keys = menu();
    two_keys.menu[0].key = "gg".into();
    assert!(r.ui.homes.update(PLUGIN, r.tab, two_keys).is_err());
    assert_eq!(r.ui.homes.here(&r.editor).unwrap().content, menu());
}

#[test]
fn the_menu_keys_work_only_outside_the_box() {
    let mut r = rig();
    assert!(!r.ui.home_key(press('m'), &r.editor));
    r.ui.docked.set_focus(TabId(r.tab.0), false);
    assert!(!r.ui.home_key(press('x'), &r.editor));
    assert!(r.ui.home_key(press('m'), &r.editor));
    let sent = r.ui.take_notices();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, methods::HOME_ACTION);
    assert_eq!(sent[0].params, json!({ "tab": r.tab.0, "action": "do-m" }));
    assert!(r.ui.home_key(press('p'), &r.editor));
    assert!(std::mem::take(&mut r.ui.homes.wants_pending));
    assert!(r.ui.home_key(press('n'), &r.editor));
    assert!(focused(&r));
}

#[test]
fn moving_stops_at_the_ends_and_enter_opens_the_line() {
    let mut r = rig();
    r.ui.docked.set_focus(TabId(r.tab.0), false);
    let selected = |r: &Rig| r.ui.homes.here(&r.editor).unwrap().selected;
    for (command, line) in [
        ("home.prev_item", 0),
        ("home.next_item", 1),
        ("home.last_item", 2),
        ("home.next_item", 2),
        ("home.first_item", 0),
    ] {
        assert_eq!(r.ui.home_command(command, &mut r.editor), None);
        assert_eq!(selected(&r), line, "{command}");
    }
    let _ = r.ui.home_command("home.open_item", &mut r.editor);
    assert!(focused(&r));
}

#[test]
fn closing_the_only_tab_leaves_an_empty_one() {
    let mut r = rig();
    let first = r.editor.tab_order()[0];
    let _ = r.editor.close_tab_by_id(first);
    assert_eq!(r.editor.tab_count(), 1);
    let home = r.editor.active_buffer_id();
    let _ = r.ui.home_command("home.close", &mut r.editor);
    assert_eq!(r.editor.tab_count(), 1);
    assert_ne!(r.editor.active_tab_id().0, r.tab.0);
    assert!(r.editor.buffer(home).is_none());
    assert!(r.ui.homes.of(PLUGIN).is_none());
}

#[test]
fn a_home_goes_with_its_plugin() {
    let mut r = rig();
    r.ui.homes.retain(&mut r.editor, &["other".to_owned()]);
    assert!(!r.editor.tabs().contains_key(&TabId(r.tab.0)));
}

#[test]
fn at_the_start_a_home_takes_the_place_of_the_empty_tab() {
    let root = tempfile::tempdir().unwrap();
    let mut ui = PluginUi::default();
    let mut editor = EditorState::new();
    let refused = open(&mut ui, &mut editor, root.path(), true);
    assert_eq!(refused.unwrap_err().code, PERMISSION_DENIED);
    ui.home.expect(PLUGIN);
    let opened = open(&mut ui, &mut editor, root.path(), true).unwrap();
    assert_eq!(editor.tab_order(), [TabId(opened.tab.0)]);
    assert!(!ui.home.is_pending());
}

#[test]
fn a_late_home_never_replaces_the_users_work() {
    let root = tempfile::tempdir().unwrap();
    let mut ui = PluginUi::default();
    let mut editor = EditorState::new();
    ui.home.expect(PLUGIN);
    editor.open_text("typed", None);
    assert!(open(&mut ui, &mut editor, root.path(), true).is_err());
    assert_eq!(editor.tab_count(), 1);
}

#[test]
fn the_box_tells_the_plugin_its_keys() {
    let mut r = rig();
    assert!(r.ui.input_key(press('a'), &mut r.editor, true));
    assert!(r.ui.input_key(plain(KeyCode::Tab), &mut r.editor, true));
    let sent = r.ui.take_notices();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, methods::UI_INPUT_KEY);
    assert_eq!(
        sent[0].params,
        json!({ "input": r.input.0, "action": "key-<Tab>" })
    );
}

#[test]
fn the_keys_under_the_box_read_as_people_say_them() {
    let mut r = rig();
    r.ui.docked.inputs.clear();
    let mut params = input_params(r.tab, &["<Tab>", "<C-a>"]);
    for (key, desc) in params.keys.iter_mut().zip(["mode", "model"]) {
        key.desc = desc.into();
    }
    r.ui.open_input(&mut r.editor, PLUGIN, params).unwrap();
    r.editor.set_last_layout_area(Rect {
        row: 0,
        col: 0,
        width: 80,
        height: 24,
    });
    let mut grid = CellGrid::new(80, 24);
    r.ui.render_home(&r.editor, &mut grid, &UiTheme::default());
    let text = |row| -> String {
        let cells = (0..80).filter_map(|col| grid.get(row, col));
        cells.map(|c| grid.resolve_grapheme(&c.grapheme)).collect()
    };
    let hints = (0..24).map(text).find(|row| row.contains("model"));
    let hints = hints.expect("the keys are under the box");
    assert_eq!(hints.trim(), "Tab mode   Ctrl-a model   Esc menu");
}

#[test]
fn a_box_refuses_keys_it_uses_itself() {
    let mut r = rig();
    let params = input_params(r.tab, &["<CR>"]);
    r.ui.docked.inputs.clear();
    for key in ["<CR>", "<Esc>", "<C-w>", "x", "<C-x><C-y>"] {
        let params = UiInputOpenParams {
            images: false,
            keys: input_params(r.tab, &[key]).keys,
            ..params.clone()
        };
        assert!(
            r.ui.open_input(&mut r.editor, PLUGIN, params).is_err(),
            "{key}"
        );
    }
}

#[test]
fn a_text_comes_back_unless_the_user_wrote_another() {
    let mut r = rig();
    let give = |text: &str| UiInputRestoreParams {
        input: r.input,
        text: text.into(),
    };
    assert!(r.ui.docked.restore("other", &give("first")).is_err());
    r.ui.docked.restore(PLUGIN, &give("first")).unwrap();
    r.ui.docked.restore(PLUGIN, &give("second")).unwrap();
    let text = &r.ui.docked.inputs[&TabId(r.tab.0)].text;
    assert_eq!(text.text(), "first");
}

#[path = "window_keys_tests.rs"]
mod window_keys;
