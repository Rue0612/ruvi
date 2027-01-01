//! Tests of the menu and of the key that opens it.

use ruvi_modal::KeyScope;

use super::items::{CODE, text_items};
use super::*;

/// The default keys, with `keymaps` (the tables of a `config.toml`) on top.
fn modal(keymaps: &str) -> ModalEngine {
    let mut modal = ModalEngine::new();
    let features = crate::keymaps::Features {
        file_tree: None,
        terminal: false,
    };
    let registry = modal.registry_mut();
    crate::keymaps::register_feature_defaults(registry, features);
    let config: RuviConfig = toml::from_str(keymaps).unwrap();
    let warnings =
        crate::keymaps::apply_user_keymaps(registry, &config.keymaps, None, &|_: &str| false);
    assert_eq!(warnings, [""; 0]);
    modal
}

fn code_items() -> TextItems {
    let scopes = [KeyScope::Global(Mode::Normal)];
    text_items(&[CODE], modal("").registry(), &scopes)
}

fn menu() -> EditorMenu {
    let mut menu = EditorMenu::default();
    menu.open_text(code_items(), (0, 0));
    menu
}

/// The label and key of each item on the text of a Rust file.
fn offered(keymaps: &str) -> Vec<(String, String)> {
    let mut editor = EditorState::new();
    editor.open_text("fn main() {}", Some("main.rs".into()));
    let id = editor.active_buffer_id();
    let buffer = editor.buffer_mut(id).unwrap();
    buffer.set_filetype(Some("rust".into()));
    let (_, groups) = text_groups(&editor, &modal(keymaps), true).unwrap();
    let items = groups.into_iter().flat_map(|group| group.items);
    items.map(|item| (item.label, item.key)).collect()
}

fn key_shown(keymaps: &str, label: &str) -> String {
    let items = offered(keymaps).into_iter();
    items.into_iter().find(|item| item.0 == label).unwrap().1
}

#[test]
fn the_text_shows_the_default_keys() {
    let keys: Vec<String> = offered("").into_iter().map(|item| item.1).collect();
    assert_eq!(keys, ["p", "gd", "grr", "grn", "gra", "K"]);
}

#[test]
fn a_command_shows_the_key_the_user_gave_it() {
    let moved = "[keymaps.normal]\ngrn = false\n\"<leader>rn\" = \"lsp.rename\"";
    assert_eq!(key_shown(moved, "Rename"), "<Space>rn");
    let taken = "[keymaps.normal]\ngd = \"scroll.center\"";
    assert_eq!(key_shown(taken, "Go to definition"), "grd");
    let in_rust = "[keymaps.filetype.rust.normal]\nK = \"scroll.center\"";
    assert_eq!(key_shown(in_rust, "Documentation"), "");
}

#[test]
fn paste_stays_without_its_key_when_the_user_took_it() {
    assert_eq!(key_shown("[keymaps.normal]\np = false", "Paste"), "");
}

#[test]
fn an_item_runs_its_command_and_not_its_key() {
    let mut host = crate::plugin::PluginHost::new();
    host.register(plugin_spec());
    assert!(host.load(PLUGIN_NAME));
    let plugin = host.get_mut::<EditorMenu>().unwrap();
    plugin.open_text(code_items(), (0, 0));
    let editor = EditorState::new();
    let registry = ruvi_modal::KeymapRegistry::new();
    let mut requests = Vec::new();
    for key in "grn".chars().map(KeyPress::char) {
        requests.extend(host.handle_key(key, &editor, &registry, (80, 24)).unwrap());
    }
    let rename = Action::Custom(CommandId::new("lsp.rename"));
    assert_eq!(requests, [HostRequest::Run(rename)]);
    assert_eq!(host.get::<EditorMenu>().unwrap().typed, None);
}

fn typed(menu: &mut EditorMenu, key: char) -> Option<MenuInput> {
    menu.read(KeyPress::new(
        ModalKeyCode::Char(key),
        ModalKeyModifiers::NONE,
    ))
}

#[test]
fn a_long_key_waits_for_its_end_before_it_takes_an_item() {
    let mut menu = menu();
    assert_eq!(typed(&mut menu, 'g'), None);
    assert_eq!(typed(&mut menu, 'r'), None);
    assert_eq!(
        typed(&mut menu, 'n'),
        Some(MenuInput::Key("grn".to_owned()))
    );
}

#[test]
fn j_and_k_move_and_capital_k_is_an_item() {
    let mut menu = menu();
    assert_eq!(typed(&mut menu, 'j'), Some(MenuInput::Down));
    assert_eq!(typed(&mut menu, 'k'), Some(MenuInput::Up));
    assert_eq!(typed(&mut menu, 'K'), Some(MenuInput::Key("K".to_owned())));
}

#[test]
fn degenerate_viewport_declines_and_clears_focus() {
    let mut menu = EditorMenu::default();
    let theme = UiTheme::default();

    // Refuses to open on a sub-minimum viewport.
    menu.sync_viewport((4, 10));
    menu.open_text(code_items(), (0, 0));
    assert!(!menu.has_focus());

    // Opens normally on a usable viewport, then clears focus when shrunk.
    menu.sync_viewport((80, 24));
    menu.open_text(code_items(), (0, 0));
    assert!(menu.has_focus());

    let mut tiny = CellGrid::new(5, 10);
    menu.render(&mut tiny, &theme);
    assert!(!menu.has_focus());

    // Stays dismissed even if the terminal later grows back.
    let mut normal = CellGrid::new(80, 24);
    menu.render(&mut normal, &theme);
    assert!(!menu.has_focus());
}
