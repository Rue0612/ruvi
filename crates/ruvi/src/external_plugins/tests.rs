use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use ruvi_core::plugin_api::STATE_EVENT_NAMES;
use ruvi_modal::{Action, KeyScope, KeySequence, ModalEngine, Mode, VisualKind};

use super::dispatch::event_params;
use super::keybind::bind_key;
use super::*;

#[test]
fn command_ids_round_trip() {
    let id = command_id("store", "Store");
    assert_eq!(id.as_str(), "plugin.store.Store");
    assert_eq!(split_command_id(id.as_str()), Some(("store", "Store")));
    assert_eq!(split_command_id("packages.open"), None);
    assert_eq!(split_command_id("plugin.nodot"), None);
}

fn key(mode: &str, lhs: &str) -> ruvi_core::packages::plugin_manifest::KeyDecl {
    ruvi_core::packages::plugin_manifest::KeyDecl {
        mode: mode.to_owned(),
        lhs: lhs.to_owned(),
        command: "Run".to_owned(),
        desc: String::new(),
    }
}

fn bound(modal: &ModalEngine, mode: Mode, lhs: &str) -> Option<Action> {
    let seq = KeySequence::parse_with(lhs, modal.registry().leaders()).unwrap();
    modal
        .registry()
        .resolve_exact(&[KeyScope::Global(mode)], seq.as_slice())
}

/// M5: a plugin cannot take a built-in key (`u`, `:`), a default key or
/// an Insert-mode letter; the key keeps working and the user is told.
#[test]
fn plugin_keys_never_replace_existing_keys() {
    let mut modal = ModalEngine::new();
    crate::keymaps::register_feature_defaults(
        modal.registry_mut(),
        crate::keymaps::Features {
            file_tree: None,
            terminal: false,
        },
    );
    let visual = Mode::Visual(VisualKind::Char);
    for (mode, scope, lhs) in [
        ("n", Mode::Normal, "u"),
        ("n", Mode::Normal, ":"),
        ("n", Mode::Normal, "<leader>sf"),
        ("i", Mode::Insert, "j"),
        ("x", visual, "d"),
    ] {
        let before = bound(&modal, scope, lhs);
        let warning = bind_key(&mut modal, "evil", &key(mode, lhs)).expect_err(lhs);
        assert!(
            warning.contains("evil") && warning.contains(lhs) && warning.contains("[keymaps]"),
            "{warning}"
        );
        assert_eq!(bound(&modal, scope, lhs), before, "{lhs} changed");
    }
}

/// A free key is bound; a second plugin cannot take the same key or one
/// that starts with it.
#[test]
fn first_plugin_keeps_its_key() {
    let mut modal = ModalEngine::new();
    bind_key(&mut modal, "first", &key("n", "<leader>jd")).unwrap();
    let first = Some(Action::Custom(command_id("first", "Run")));
    assert_eq!(bound(&modal, Mode::Normal, "<leader>jd"), first);
    assert!(bind_key(&mut modal, "second", &key("n", "<leader>jd")).is_err());
    assert!(bind_key(&mut modal, "second", &key("n", "<leader>jdx")).is_err());
    assert_eq!(bound(&modal, Mode::Normal, "<leader>jd"), first);
}

/// The user's `[keymaps]` always win: a key they bound or turned off is
/// not taken, and a key they bound to the plugin's own command is fine.
#[test]
fn user_keymaps_win_over_plugin_keys() {
    let mut modal = ModalEngine::new();
    let mut keymaps = crate::config::KeymapsConfig::default();
    let normal = keymaps.contexts.entry("normal".to_owned()).or_default();
    normal.insert(
        "<leader>jd".to_owned(),
        crate::config::KeymapValue::Action("plugin.demo.Run".to_owned()),
    );
    normal.insert("<F5>".to_owned(), crate::config::KeymapValue::Off(false));
    let warnings =
        crate::keymaps::apply_user_keymaps(modal.registry_mut(), &keymaps, None, &|_| true);
    assert!(warnings.is_empty(), "{warnings:?}");
    // Same key, same command: nothing to warn about.
    bind_key(&mut modal, "demo", &key("n", "<leader>jd")).unwrap();
    // The user's key to another plugin, and a key they turned off.
    assert!(bind_key(&mut modal, "other", &key("n", "<leader>jd")).is_err());
    assert!(bind_key(&mut modal, "other", &key("n", "<F5>")).is_err());
    assert_eq!(
        bound(&modal, Mode::Normal, "<leader>jd"),
        Some(Action::Custom(command_id("demo", "Run")))
    );
}

/// A Visual key is bound in all three Visual modes or in none.
#[test]
fn visual_keys_bind_in_every_visual_mode() {
    let mut modal = ModalEngine::new();
    bind_key(&mut modal, "demo", &key("x", "<F6>")).unwrap();
    for kind in [VisualKind::Char, VisualKind::Line, VisualKind::Block] {
        assert!(bound(&modal, Mode::Visual(kind), "<F6>").is_some());
    }
}

#[test]
fn a_plugin_that_is_not_installed_is_skipped_quietly() {
    use ruvi_core::packages::plugins::PluginSpec;
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        state_dir: tmp.path().join("state"),
    };
    let config = RuviConfig {
        plugin: vec![PluginSpec {
            name: "ghost".to_owned(),
            ..PluginSpec::default()
        }],
        ..RuviConfig::default()
    };
    let (loaded, warnings) = Externals::load(
        &config,
        &paths,
        None,
        None,
        Arc::new(|| {}),
        Arc::new(|_| {}),
    );
    assert!(loaded.is_none());
    assert_eq!(warnings, [] as [&str; 0]);
}

#[test]
fn key_hints_are_not_plugin_events() {
    assert!(event_params(&PluginEvent::KeyHints(None)).is_none());
    let (name, params) = event_params(&PluginEvent::InsertEnter).unwrap();
    assert_eq!(
        (name, params.event.as_str()),
        ("InsertEnter", "InsertEnter")
    );
}

#[test]
fn every_event_name_plugins_can_use_has_a_mapping() {
    use ruvi_core::editor::BufferId;
    let path = PathBuf::from("/x");
    let events = [
        PluginEvent::BufReadPost {
            buffer: BufferId(1),
            path: path.clone(),
        },
        PluginEvent::BufWritePost {
            buffer: BufferId(1),
            path: path.clone(),
        },
        PluginEvent::InsertEnter,
        PluginEvent::InsertLeave,
        PluginEvent::CursorHold,
        PluginEvent::ColorScheme,
        PluginEvent::FileDidRename {
            old_path: path.clone(),
            new_path: path,
        },
    ];
    let names: BTreeSet<&str> = events
        .iter()
        .filter_map(event_params)
        .map(|(n, _)| n)
        .collect();
    for name in ruvi_protocols::plugin::EVENT_NAMES {
        // TextYankPost needs a yank record; it is covered by the match.
        // State events come from `Externals::watch`, not lifecycle events.
        if *name != "TextYankPost" && !STATE_EVENT_NAMES.contains(name) {
            assert!(names.contains(name), "{name} has no mapping");
        }
    }
}
