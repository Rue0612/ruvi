//! Default keys of the features (file tree, picker, LSP, terminal, plugin
//! review), the `[keymaps]` section of `config.toml`, and the
//! `:help keymaps` listing.
//!
//! The editing core's own defaults are in `ruvi_modal::keymap_spec`. Both
//! tables go through the same code path as the user's keys, so a user key
//! can change, add or disable any default (`:help config`, "Keymaps").

use std::collections::BTreeMap;
use std::fmt::Write as _;

use ruvi_core::editor::FloatId;
use ruvi_modal::keymap_spec::{
    BUILTIN_DEFAULTS, BindEnv, Binding, DefaultBinding, bind, name_of_action, register_defaults,
    register_groups,
};
use ruvi_modal::{KeyScope, KeymapRegistry, Mode};

use crate::config::{KeymapValue, KeymapsConfig};

use crate::external_plugins::{MAP_KEYS, MAP_TOGGLE_KEYS, REVIEW_GROUPS, REVIEW_KEYS};
use crate::features::file_tree::{CONTEXT as FILE_TREE_CONTEXT, KEYS_GLOBAL, KEYS_POPUP};

const fn row(
    context: &'static str,
    keys: &'static str,
    action: &'static str,
    desc: &'static str,
) -> DefaultBinding {
    DefaultBinding {
        context,
        keys,
        action,
        desc,
    }
}

/// External terminal.
const TERMINAL: &[DefaultBinding] = &[row(
    "normal",
    "<leader>tt",
    "external_term.open",
    "Open external terminal in current file directory",
)];

/// File picker and live grep.
const PICKER: &[DefaultBinding] = &[
    row("normal", "<leader>sf", "picker.files", "[S]earch [F]iles"),
    row("normal", "<leader>sg", "picker.grep", "[S]earch by [G]rep"),
];

/// Hover and "go to" keys.
const LSP: &[DefaultBinding] = &[
    row("normal", "K", "lsp.hover", "LSP: Hover documentation"),
    row(
        "normal",
        "grd",
        "lsp.definition",
        "LSP: [G]oto [D]efinition",
    ),
    row("normal", "gd", "lsp.definition", "LSP: [G]oto [D]efinition"),
    row(
        "normal",
        "grD",
        "lsp.declaration",
        "LSP: [G]oto [D]eclaration",
    ),
    row(
        "normal",
        "gri",
        "lsp.implementation",
        "LSP: [G]oto [I]mplementation",
    ),
    row(
        "normal",
        "grt",
        "lsp.type_definition",
        "LSP: [G]oto [T]ype Definition",
    ),
    row(
        "normal",
        "grr",
        "lsp.references",
        "LSP: [G]oto [R]eferences",
    ),
    row(
        "insert",
        "<C-k>",
        "lsp.signature_help",
        "LSP: Signature help",
    ),
    row("normal", "grn", "lsp.rename", "LSP: [R]e[n]ame"),
    row("normal", "<leader>f", "lsp.format", "[F]ormat buffer"),
    row("visual", "<leader>f", "lsp.format", "[F]ormat buffer"),
    row(
        "normal",
        "gra",
        "lsp.code_action",
        "LSP: [G]oto Code [A]ction",
    ),
    row(
        "visual",
        "gra",
        "lsp.code_action",
        "LSP: [G]oto Code [A]ction",
    ),
];

/// Which features are on, so that only their keys exist.
#[derive(Clone, Copy, Debug)]
pub struct Features {
    /// The file tree popup, when it is enabled.
    pub file_tree: Option<FloatId>,
    /// `<leader>tt` (an external terminal command is set).
    pub terminal: bool,
}

fn all_tables() -> [&'static [DefaultBinding]; 9] {
    [
        BUILTIN_DEFAULTS,
        KEYS_GLOBAL,
        KEYS_POPUP,
        TERMINAL,
        PICKER,
        LSP,
        REVIEW_KEYS,
        MAP_KEYS,
        MAP_TOGGLE_KEYS,
    ]
}

/// Whether some feature handles the command `id` (a typo in `[keymaps]` is not one).
fn is_known_command(id: &str) -> bool {
    all_tables()
        .iter()
        .any(|t| t.iter().any(|d| d.action == id))
}

fn popup_of(tree: Option<FloatId>) -> impl Fn(&str) -> Option<FloatId> {
    move |name| (name == FILE_TREE_CONTEXT).then_some(tree).flatten()
}

/// Registers the default keys of the features that are on.
pub fn register_feature_defaults(registry: &mut KeymapRegistry, features: Features) {
    let popup = popup_of(features.file_tree);
    let env = BindEnv {
        popup: &popup,
        is_command: None,
    };
    register_defaults(registry, PICKER, &env);
    register_defaults(registry, LSP, &env);
    register_defaults(registry, REVIEW_KEYS, &env);
    register_defaults(registry, MAP_TOGGLE_KEYS, &env);
    register_defaults(registry, MAP_KEYS, &env);
    register_groups(registry, REVIEW_GROUPS);
    if features.file_tree.is_some() {
        register_defaults(registry, KEYS_GLOBAL, &env);
        register_defaults(registry, KEYS_POPUP, &env);
    }
    if features.terminal {
        register_defaults(registry, TERMINAL, &env);
    }
}

fn apply_context(
    registry: &mut KeymapRegistry,
    context: &str,
    keys: &BTreeMap<String, KeymapValue>,
    env: &BindEnv<'_>,
    warnings: &mut Vec<String>,
) {
    for (notation, value) in keys {
        let binding = match value {
            KeymapValue::Off(false) => Binding::Unmap,
            KeymapValue::Action(a) if a.is_empty() => Binding::Unmap,
            KeymapValue::Off(true) => {
                warnings.push(format!(
                    "[keymaps.{context}] {notation}: `true` is not an action (use `false` to disable the key)"
                ));
                continue;
            }
            KeymapValue::Action(action) => Binding::To { action, desc: None },
            KeymapValue::Detailed { action, desc } => Binding::To {
                action,
                desc: desc.as_deref(),
            },
        };
        if let Err(e) = bind(registry, context, notation, binding, env) {
            warnings.push(format!("[keymaps.{context}] {notation}: {e}"));
        }
    }
}

/// Applies the user's `[keymaps]` on top of the defaults; returns one warning
/// per entry that could not be applied (the rest still are).
pub fn apply_user_keymaps(
    registry: &mut KeymapRegistry,
    config: &KeymapsConfig,
    tree: Option<FloatId>,
    plugin_command: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let popup = popup_of(tree);
    let known = |id: &str| is_known_command(id) || plugin_command(id);
    let env = BindEnv {
        popup: &popup,
        is_command: Some(&known),
    };
    let mut warnings = Vec::new();
    for (context, keys) in &config.contexts {
        apply_context(registry, context, keys, &env, &mut warnings);
    }
    for (ft, modes) in &config.filetype {
        for (mode, keys) in modes {
            let context = format!("filetype.{ft}.{mode}");
            apply_context(registry, &context, keys, &env, &mut warnings);
        }
    }
    warnings
}

fn scope_label(scope: &KeyScope, tree: Option<FloatId>) -> String {
    fn mode(m: Mode) -> &'static str {
        match m {
            Mode::Normal => "normal",
            Mode::Insert => "insert",
            Mode::Command => "command",
            Mode::Visual(_) => "visual",
            Mode::OperatorPending => "operator_pending",
            Mode::Select => "select",
        }
    }
    match scope {
        KeyScope::Global(m) => mode(*m).to_owned(),
        KeyScope::ModeFiletype { mode: m, filetype } => format!("filetype.{filetype}.{}", mode(*m)),
        KeyScope::Popup(id) if Some(*id) == tree => FILE_TREE_CONTEXT.to_owned(),
        KeyScope::Popup(_) => "popup".to_owned(),
        KeyScope::Buffer(_) => "buffer".to_owned(),
    }
}

/// The effective keys (defaults plus `[keymaps]`) as Markdown for `:help keymaps`.
#[must_use]
pub fn describe(registry: &KeymapRegistry, tree: Option<FloatId>) -> String {
    let mut sections: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    for (scope, entry) in registry.all_entries() {
        let label = scope_label(&scope, tree);
        let rows = sections.entry(label).or_default();
        let (keys, action) = (
            entry.sequence.to_notation(),
            name_of_action(&entry.action).unwrap_or_else(|| "(built in)".to_owned()),
        );
        // Visual scopes repeat for `v`, `V` and `<C-v>`; show one row.
        if !rows.iter().any(|(k, a, _)| *k == keys && *a == action) {
            rows.push((keys, action, entry.description.to_string()));
        }
    }
    let leaders = registry.leaders();
    let mut out = format!(
        "# Keymaps\n\nThe keys in effect now: the defaults plus your `[keymaps]` section of\n\
         `config.toml` (`:help config`). `<leader>` is `{}`, `<localleader>` is `{}`.\n\n",
        leaders.leader.to_notation(),
        leaders.localleader.to_notation(),
    );
    for (label, rows) in sections {
        let _ = write!(
            out,
            "## {label}\n\n| Keys | Action | What it does |\n| --- | --- | --- |\n"
        );
        for (keys, action, desc) in rows {
            let keys = keys.replace('|', "\\|");
            let _ = writeln!(out, "| `{keys}` | `{action}` | {desc} |");
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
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
}
