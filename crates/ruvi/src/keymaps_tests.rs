use super::*;
use ruvi_modal::{Action, ModalEngine};

const TREE: FloatId = FloatId(7);

fn registry() -> KeymapRegistry {
    let mut engine = ModalEngine::new();
    register_feature_defaults(
        engine.registry_mut(),
        Features {
            file_tree: Some(TREE),
            terminal: true,
        },
    );
    engine.registry().clone()
}

fn user(toml: &str) -> KeymapsConfig {
    toml::from_str::<crate::config::RuviConfig>(toml)
        .unwrap()
        .keymaps
}

fn exact(r: &KeymapRegistry, scope: KeyScope, keys: &str) -> Option<Action> {
    let seq = ruvi_modal::KeySequence::parse_with(keys, r.leaders()).unwrap();
    r.resolve_exact(&[scope], seq.as_slice())
}

#[test]
fn every_default_names_an_action_that_exists() {
    // Each table row is bound by `register_defaults`, which panics on a bad row.
    let r = registry();
    for t in all_tables() {
        for d in t {
            assert!(
                d.action.contains('.')
                    || ruvi_modal::keymap_spec::action_from_name(d.action).is_some(),
                "{}",
                d.action
            );
            assert_ne!(d.desc, "");
        }
    }
    assert_ne!(r.all_entries(), [] as [_; 0]);
}

#[test]
fn plugin_keys_can_be_rebound_and_disabled_like_any_key() {
    // The plugin's default key is bound first (as `main` does), then the
    // user's `[keymaps]` change it: move one, disable another, and bind a
    // new key to a plugin command. A command no plugin declares is a typo.
    let known = |id: &str| id == "plugin.store.Store" || id == "plugin.store.Other";
    let mut r = registry();
    let normal = KeyScope::Global(Mode::Normal);
    let store = ruvi_modal::CommandId::new("plugin.store.Store");
    for keys in ["<leader>ps", "<leader>po"] {
        r.bind_notation(normal.clone(), keys, Action::Custom(store.clone()), "Store")
            .unwrap();
    }
    let cfg = user(
        r#"
        [keymaps.normal]
        "<leader>ps" = false
        "<leader>pS" = "plugin.store.Store"
        "<leader>pO" = { action = "plugin.store.Other", desc = "Other" }
        "<leader>pX" = "plugin.store.Nope"
        "#,
    );
    let warnings = apply_user_keymaps(&mut r, &cfg, Some(TREE), &known);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("plugin.store.Nope"), "{warnings:?}");
    let cmd = |id: &str| Some(Action::Custom(ruvi_modal::CommandId::new(id)));
    assert_eq!(exact(&r, normal.clone(), "<leader>ps"), None, "disabled");
    assert_eq!(
        exact(&r, normal.clone(), "<leader>po"),
        cmd("plugin.store.Store")
    );
    assert_eq!(
        exact(&r, normal.clone(), "<leader>pS"),
        cmd("plugin.store.Store")
    );
    assert_eq!(exact(&r, normal, "<leader>pO"), cmd("plugin.store.Other"));
}

#[test]
fn m_and_o_switch_only_in_the_map_tab_and_m_can_be_unmapped() {
    use ruvi_modal::keymap_spec::{MAP_EDIT_FILETYPE, MAP_FILETYPE};
    let layer = |ft: &str| KeyScope::ModeFiletype {
        mode: Mode::Normal,
        filetype: ft.into(),
    };
    let toggle = Some(Action::Custom(ruvi_modal::CommandId::new(
        "review.toggle_map",
    )));
    let mut r = registry();
    assert_eq!(exact(&r, layer(MAP_FILETYPE), "m"), toggle);
    assert_eq!(exact(&r, layer(MAP_EDIT_FILETYPE), "m"), toggle);
    assert_eq!(exact(&r, KeyScope::Global(Mode::Normal), "m"), None);
    let overview = Some(Action::Custom(ruvi_modal::CommandId::new(
        "review.toggle_overview",
    )));
    assert_eq!(exact(&r, layer(MAP_FILETYPE), "o"), overview);
    assert_eq!(
        exact(&r, layer(MAP_EDIT_FILETYPE), "o"),
        None,
        "o opens a line"
    );
    let normal = KeyScope::Global(Mode::Normal);
    assert_eq!(exact(&r, normal, "<leader>hto"), overview);
    let cfg = user("[keymaps.map]\nm = false\n[keymaps.map_edit]\nm = false\n");
    assert_eq!(
        apply_user_keymaps(&mut r, &cfg, Some(TREE), &|_| false),
        [] as [String; 0]
    );
    assert_eq!(exact(&r, layer(MAP_FILETYPE), "m"), None);
    assert_eq!(exact(&r, layer(MAP_EDIT_FILETYPE), "m"), None);
}

#[test]
fn user_keys_change_add_and_disable_feature_keys() {
    let mut r = registry();
    let cfg = user(
        r#"
        [keymaps.normal]
        "<leader>sf" = "picker.grep"
        "<leader>sg" = false
        "<leader>w" = { action = ":write", desc = "Save file" }
        "<leader>e" = "file_tree.toggle"
        "<C-z>" = ""

        [keymaps.file_tree]
        q = false
        "<C-j>" = "file_tree.down"

        [keymaps.filetype.rust.normal]
        "<leader>sf" = "none"
        "#,
    );
    let warnings = apply_user_keymaps(&mut r, &cfg, Some(TREE), &|_| false);
    assert!(warnings.is_empty(), "{warnings:?}");
    let normal = KeyScope::Global(Mode::Normal);
    let cmd = |id: &str| Some(Action::Custom(ruvi_modal::CommandId::new(id)));
    assert_eq!(exact(&r, normal.clone(), "<leader>sf"), cmd("picker.grep"));
    assert_eq!(exact(&r, normal.clone(), "<leader>sg"), None);
    assert_eq!(
        exact(&r, normal.clone(), "<leader>e"),
        cmd("file_tree.toggle")
    );
    assert_eq!(exact(&r, normal.clone(), "<C-z>"), None);
    assert!(matches!(
        exact(&r, normal, "<leader>w"),
        Some(Action::Write(None))
    ));
    let popup = KeyScope::Popup(TREE);
    assert_eq!(exact(&r, popup.clone(), "q"), None);
    assert_eq!(exact(&r, popup, "<C-j>"), cmd("file_tree.down"));
    let rust = KeyScope::ModeFiletype {
        mode: Mode::Normal,
        filetype: "rust".into(),
    };
    assert_eq!(exact(&r, rust, "<leader>sf"), Some(Action::NoOp));
}

#[test]
fn mistakes_are_reported_and_the_rest_still_applies() {
    let mut r = registry();
    let cfg = user(
        r#"
        [keymaps.normal]
        "<leader>a" = "picker.nope"
        "<leader>b" = true
        "<bad" = "fold.toggle"
        "<leader>c" = "fold.toggle"

        [keymaps.nowhere]
        x = "fold.toggle"
        "#,
    );
    let warnings = apply_user_keymaps(&mut r, &cfg, Some(TREE), &|_| false);
    assert_eq!(warnings.len(), 4, "{warnings:?}");
    assert_eq!(
        exact(&r, KeyScope::Global(Mode::Normal), "<leader>c"),
        Some(Action::FoldToggle(1))
    );
}

#[test]
fn leader_follows_the_config() {
    let mut engine = ModalEngine::with_leaders(ruvi_modal::Leaders {
        leader: ruvi_modal::KeyPress::char(','),
        localleader: ruvi_modal::KeyPress::char(' '),
    });
    register_feature_defaults(
        engine.registry_mut(),
        Features {
            file_tree: None,
            terminal: false,
        },
    );
    let r = engine.registry();
    assert!(exact(r, KeyScope::Global(Mode::Normal), ",sf").is_some());
    assert!(exact(r, KeyScope::Global(Mode::Normal), "<Space>sf").is_none());
    assert!(
        exact(r, KeyScope::Global(Mode::Normal), "\\").is_none(),
        "tree keys exist only when the tree is on"
    );
}

#[test]
fn help_lists_the_effective_keys() {
    let mut r = registry();
    let cfg = user("[keymaps.normal]\n\"<leader>sg\" = false\n\"<leader>w\" = \":write\"\n");
    apply_user_keymaps(&mut r, &cfg, Some(TREE), &|_| false);
    let text = describe(&r, Some(TREE));
    assert!(text.contains("## file_tree"), "{text}");
    assert!(text.contains("`<Space>sf`"));
    assert!(!text.contains("<Space>sg"), "disabled keys are not listed");
    assert!(text.contains("`<Space>w`"));
}

#[test]
fn normal_home_keymaps_export_effective_bindings_and_omit_disabled() {
    let mut r = registry();
    let initial = normal_home_keymaps(&r);
    let find_action = |list: &[ruvi_protocols::plugin::HomeKeymap], action: &str| {
        list.iter().find(|k| k.action == action).cloned()
    };
    let files = find_action(&initial, "picker.files").expect("picker.files present");
    assert_eq!(files.keys, "<Space>sf");
    assert_eq!(files.desc, "[S]earch [F]iles");
    let grep = find_action(&initial, "picker.grep").expect("picker.grep present");
    assert_eq!(grep.keys, "<Space>sg");
    let tree = find_action(&initial, "file_tree.toggle").expect("file_tree.toggle present");
    assert_eq!(tree.keys, "\\");
    assert_eq!(tree.desc, "Toggle file tree");

    // Remapping picker.files and disabling picker.grep and file_tree.toggle
    // updates or hides them from the exported list.
    let cfg = user(
        r#"
        [keymaps.normal]
        "<leader>sf" = false
        "<leader>ff" = "picker.files"
        "<leader>sg" = false
        "<Bslash>" = "none"
        "#,
    );
    let warnings = apply_user_keymaps(&mut r, &cfg, Some(TREE), &|_| false);
    assert_eq!(warnings, [] as [String; 0]);

    let updated = normal_home_keymaps(&r);
    let remapped = find_action(&updated, "picker.files").expect("remapped picker.files present");
    assert_eq!(remapped.keys, "<Space>ff");
    assert_eq!(find_action(&updated, "picker.grep"), None);
    assert_eq!(find_action(&updated, "file_tree.toggle"), None);
}
