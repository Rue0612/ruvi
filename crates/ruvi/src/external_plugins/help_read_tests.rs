use ruvi_core::editor::FloatId;
use ruvi_core::packages::plugin_manifest::CommandDecl;
use ruvi_protocols::plugin::HelpKey;

use super::super::complete::manifest_command;
use super::*;
use crate::config::RuviConfig;
use crate::keymaps::{Features, apply_user_keymaps, register_feature_defaults};

const TREE: FloatId = FloatId(7);
const HARNESS: &str = "plugin.harness.Harness";

/// The editor with every feature on, a plugin's command, and `[keymaps]`.
fn modal(keymaps: &str) -> ModalEngine {
    let mut modal = ModalEngine::new();
    let features = Features {
        file_tree: Some(TREE),
        terminal: true,
    };
    register_feature_defaults(modal.registry_mut(), features);
    let command: CommandDecl = toml::from_str(
        "name = \"Harness\"\ndesc = \"Agents\"\nargs = [{ name = \"map\", desc = \"Map of agents\" }]",
    )
    .unwrap();
    assert!(modal.register_user_command("Harness", manifest_command("harness", &command)));
    let config: RuviConfig = toml::from_str(keymaps).unwrap();
    let warnings = apply_user_keymaps(modal.registry_mut(), &config.keymaps, Some(TREE), &|id| {
        id == HARNESS
    });
    assert_eq!(warnings, [] as [&str; 0]);
    modal
}

fn read(keymaps: &str) -> HelpKeysResult {
    keys(&modal(keymaps), 'y')
}

fn desc<'a>(rows: &'a [HelpKey], context: &str, keys: &str) -> Option<&'a str> {
    rows.iter()
        .find(|row| row.context == context && row.keys == keys)
        .map(|row| row.desc.as_str())
}

#[test]
fn topics_are_the_pages_of_this_ruvi() {
    let sent = topics().topics;
    let pages = crate::help::all_topics();
    assert_eq!(sent.len(), pages.len());
    for (sent, page) in sent.iter().zip(pages) {
        assert_eq!((&*sent.name, &*sent.title), (page.name, page.title));
        assert_eq!(sent.aliases, page.aliases);
        assert_eq!(sent.text, page.markdown);
    }
}

/// Every default is in effect, so none is `off`, and each context has the
/// name `[keymaps]` uses.
#[test]
fn defaults_are_listed_under_the_names_of_the_config() {
    let read = read("");
    assert_eq!(read.off, []);
    assert_eq!(read.leader, "<Space>");
    let find = |context, keys| desc(&read.keys, context, keys);
    assert_eq!(
        find("normal", "<Space>tt"),
        Some("Open external terminal in current file directory")
    );
    for context in ["file_tree", "tab_list", "map", "chat", "home", "visual"] {
        assert!(read.keys.iter().any(|k| k.context == context), "{context}");
    }
    assert!(!read.keys.iter().any(|k| k.context.contains("ruvi-")));
    let visual = |k: &&HelpKey| k.context == "visual" && k.keys == "<C-Left>";
    assert_eq!(read.keys.iter().filter(visual).count(), 1);
}

#[test]
fn a_moved_or_disabled_key_is_off_and_its_new_key_is_listed() {
    let read = read(
        "[keymaps.normal]\n\"<leader>tt\" = false\n\"<leader>x\" = \"external_term.open\"\n\
         \"<leader>q\" = \"wrap.toggle\"\n\"dd\" = false",
    );
    assert_eq!(desc(&read.keys, "normal", "<Space>tt"), None);
    let moved = desc(&read.keys, "normal", "<Space>x");
    assert_eq!(moved, desc(&read.off, "normal", "<Space>tt"));
    assert_ne!(moved, None);
    // A key that does something else now is in both lists.
    let now = desc(&read.keys, "normal", "<Space>q");
    assert_eq!(now, Some("Toggle line wrap"));
    let before = desc(&read.off, "normal", "<Space>q");
    assert_eq!(before, Some("Open diagnostic [Q]uickfix list"));
    assert_eq!(desc(&read.off, "normal", "dd"), Some(""));
}

#[test]
fn a_plugin_command_brings_its_arguments_and_its_keys() {
    let read = read(&format!("[keymaps.normal]\n\"<leader>h\" = \"{HARNESS}\""));
    assert_eq!(desc(&read.keys, "normal", "<Space>h"), Some("Agents"));
    let [command] = &read.commands[..] else {
        panic!("{:?}", read.commands);
    };
    assert_eq!((&*command.name, &*command.desc), ("harness", "Agents"));
    assert_eq!(command.args[0].name, "map");
    assert_eq!(command.args[0].desc, "Map of agents");
}

/// `config.toml` can hold paths and secrets: nothing the user wrote leaves.
#[test]
fn text_the_user_wrote_never_leaves() {
    let read = read(
        "[keymaps.normal]\n\"<leader>1\" = \":e /home/me/SECRET\"\n\
         \"<leader>2\" = { action = \":e /home/me/SECRET\", desc = \"SECRET\" }\n\
         \"<leader>3\" = { action = \"wrap.toggle\", desc = \"SECRET\" }\n\
         \"<leader>4\" = \":s/SECRET/x/\"\n\
         \"<leader>5\" = { action = \":w\", desc = \":w SECRET\" }",
    );
    let sent = serde_json::to_string(&read).unwrap();
    assert!(!sent.contains("SECRET"), "{sent}");
    let find = |keys| desc(&read.keys, "normal", keys);
    assert_eq!(find("<Space>1"), Some(":e"));
    assert_eq!(find("<Space>2"), Some(USERS_OWN));
    assert_eq!(find("<Space>3"), Some("Toggle line wrap"));
    assert_eq!(find("<Space>4"), Some(USERS_OWN));
}

#[test]
fn the_approve_key_and_another_leader_are_said() {
    let read = keys(&modal(""), 'a');
    assert!(desc(&read.keys, "dialog", "a").is_some());
    let mut other = ModalEngine::new();
    let comma = ruvi_modal::KeyPress::char(',');
    let leaders = ruvi_modal::Leaders {
        leader: comma,
        ..other.registry().leaders()
    };
    *other.registry_mut() = ruvi_modal::KeymapRegistry::with_leaders(leaders);
    assert_eq!(keys(&other, 'y').leader, ",");
}
