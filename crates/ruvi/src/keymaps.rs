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
use ruvi_modal::{Action, KeyScope, KeySequence, KeymapRegistry, Mode};

use crate::app::git_changes;
use crate::config::{
    APPROVE_ACTION, DIALOG_CONTEXT, KeymapValue, KeymapsConfig, approve_letter, is_approve,
};

use crate::debugger;
use crate::external_plugins::{KEY_TABLES, REVIEW_GROUPS};
use crate::features::file_tree::{CONTEXT as FILE_TREE_CONTEXT, KEYS_GLOBAL, KEYS_POPUP};
use crate::features::picker::choose::{
    CONTEXT as TAB_LIST_CONTEXT, FLOAT as TAB_LIST_FLOAT, KEYS as KEYS_TAB_LIST,
};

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

/// The picker: files, live grep, recent files, open tabs and its lists.
const PICKER: &[DefaultBinding] = &[
    row(
        "normal",
        "<leader>ss",
        "picker.searches",
        "[S]earch and [S]elect a search",
    ),
    row("normal", "<leader>sr", "picker.resume", "[S]earch [R]esume"),
    row(
        "normal",
        "<leader>sn",
        "picker.config",
        "[S]earch Ruvi co[N]fig files",
    ),
    row("normal", "<leader>sh", "picker.help", "[S]earch [H]elp"),
    row(
        "normal",
        "<leader>sk",
        "picker.keymaps",
        "[S]earch [K]eymaps",
    ),
    row(
        "normal",
        "<leader>sw",
        "picker.word",
        "[S]earch current [W]ord",
    ),
    row(
        "normal",
        "<leader>sc",
        "picker.commands",
        "[S]earch [C]ommands",
    ),
    row(
        "normal",
        "<leader>/",
        "picker.lines",
        "[/] Search the lines of this file",
    ),
    row(
        "normal",
        "gO",
        "picker.symbols",
        "LSP: Open Document Symbols",
    ),
    row(
        "normal",
        "gW",
        "picker.project_symbols",
        "LSP: Open Workspace Symbols",
    ),
    row(
        "normal",
        "<leader>sd",
        "picker.problems",
        "[S]earch [D]iagnostics",
    ),
    row("normal", "<leader>sf", "picker.files", "[S]earch [F]iles"),
    row("normal", "<leader>sg", "picker.grep", "[S]earch by [G]rep"),
    row(
        "normal",
        "<leader>s/",
        "picker.grep_open",
        "[S]earch [/] in Open Files",
    ),
    row(
        "normal",
        "<leader>s.",
        "picker.recent",
        "[S]earch Recent Files (\".\" for repeat)",
    ),
    row(
        "normal",
        "<leader><leader>",
        "picker.buffers",
        "[ ] Find open tabs",
    ),
];

/// Hover and "go to" keys.
pub(crate) const LSP: &[DefaultBinding] = &[
    row("normal", "K", "lsp.hover", "LSP: Hover documentation"),
    row(
        "normal",
        "<leader>uh",
        "lsp.inlay_hints_toggle",
        "LSP: Toggle Inlay [H]ints",
    ),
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

/// Keyboard triggers for the editor context menu.
pub(crate) const CONTEXT_MENU: &[DefaultBinding] = &[
    row(
        "normal",
        "<leader>m",
        "context_menu.open",
        "Open context [M]enu",
    ),
    row(
        "visual",
        "<leader>m",
        "context_menu.open",
        "Open context [M]enu",
    ),
    row("insert", "<F10>", "context_menu.open", "Open context menu"),
];

/// Which features are on, so that only their keys exist.
#[derive(Clone, Copy, Debug)]
pub struct Features {
    /// The file tree popup, when it is enabled.
    pub file_tree: Option<FloatId>,
    /// `<leader>tt` (an external terminal command is set).
    pub terminal: bool,
}

const FIRST_ALWAYS_ON_TABLE: usize = 4;

/// Every default key, of features that are off too.
pub(crate) fn default_rows() -> impl Iterator<Item = &'static DefaultBinding> {
    all_tables().into_iter().flatten()
}

fn all_tables() -> Vec<&'static [DefaultBinding]> {
    let own = [
        BUILTIN_DEFAULTS,
        KEYS_GLOBAL,
        KEYS_POPUP,
        TERMINAL,
        PICKER,
        LSP,
        KEYS_TAB_LIST,
        CONTEXT_MENU,
        git_changes::KEYS,
        debugger::KEYS,
    ];
    own.into_iter().chain(KEY_TABLES).collect()
}

/// Whether some feature handles the command `id` (a typo in `[keymaps]` is not one).
fn is_known_command(id: &str) -> bool {
    all_tables()
        .iter()
        .any(|t| t.iter().any(|d| d.action == id))
}

fn popup_of(tree: Option<FloatId>) -> impl Fn(&str) -> Option<FloatId> {
    move |name| match name {
        TAB_LIST_CONTEXT => Some(TAB_LIST_FLOAT),
        FILE_TREE_CONTEXT => tree,
        _ => None,
    }
}

/// Registers the default keys of the features that are on.
pub fn register_feature_defaults(registry: &mut KeymapRegistry, features: Features) {
    let popup = popup_of(features.file_tree);
    let env = BindEnv {
        popup: &popup,
        is_command: None,
    };
    for table in &all_tables()[FIRST_ALWAYS_ON_TABLE..] {
        register_defaults(registry, table, &env);
    }
    register_groups(registry, REVIEW_GROUPS);
    register_groups(registry, git_changes::GROUPS);
    register_groups(registry, debugger::GROUPS);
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
        // Questions read their one key themselves (`RuviConfig::approve_key`).
        if context == DIALOG_CONTEXT {
            warnings.extend(dialog_warnings(keys));
            continue;
        }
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

/// What in `[keymaps.dialog]` cannot be used.
fn dialog_warnings(keys: &BTreeMap<String, KeymapValue>) -> impl Iterator<Item = String> {
    keys.iter()
        .filter(|(keys, value)| !is_approve(value) || approve_letter(keys).is_none())
        .map(|(keys, _)| {
            format!(
                "[keymaps.{DIALOG_CONTEXT}] {keys}: only one letter, not j, k or q, \
                 bound to \"{APPROVE_ACTION}\""
            )
        })
}

pub(crate) fn scope_label(scope: &KeyScope, tree: Option<FloatId>) -> String {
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
        KeyScope::Popup(id) if *id == TAB_LIST_FLOAT => TAB_LIST_CONTEXT.to_owned(),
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
            rows.push((keys, action, entry.description.clone()));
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

/// Resolves the live key hint for a custom command `command_id` across `scopes`.
///
/// Prefers `preferred_default` when still bound, then any bound entry from
/// `defaults`, then the most recently bound user key, or `""` if unbound.
#[must_use]
pub(crate) fn key_hint_for_command(
    registry: &KeymapRegistry,
    scopes: &[KeyScope],
    defaults: &[DefaultBinding],
    preferred_default: Option<&str>,
    command_id: &str,
) -> String {
    let mut bound: Vec<String> = Vec::new();
    for scope in scopes {
        for entry in registry.entries_for_scope(scope) {
            if matches!(&entry.action, Action::Custom(c) if c.as_str() == command_id)
                && registry.resolve_exact(scopes, &entry.sequence.0).as_ref() == Some(&entry.action)
            {
                let notation = entry.sequence.to_notation();
                if !bound.contains(&notation) {
                    bound.push(notation);
                }
            }
        }
    }
    if let Some(pref) = preferred_default
        && bound.iter().any(|b| b == pref)
    {
        return pref.to_owned();
    }
    if let Some(def) = defaults
        .iter()
        .filter(|d| d.action == command_id)
        .find(|d| bound.iter().any(|b| b == d.keys))
    {
        return def.keys.to_owned();
    }
    bound.pop().unwrap_or_default()
}

/// Resolves the live key hint for a built-in modal grammar action (such as
/// Visual `y`/`d` or Normal/Visual `p`).
///
/// Returns an explicit binding from `registry` when present, otherwise
/// `default_key` if it has not been unmapped or remapped in `scopes`, or `""`
/// when unbound.
#[must_use]
pub(crate) fn key_hint_for_grammar_action(
    registry: &KeymapRegistry,
    scopes: &[KeyScope],
    action: &Action,
    default_key: &str,
) -> String {
    let mut bound: Vec<String> = Vec::new();
    for scope in scopes {
        for entry in registry.entries_for_scope(scope) {
            if entry.action == *action
                && registry.resolve_exact(scopes, &entry.sequence.0).as_ref() == Some(action)
            {
                let notation = entry.sequence.to_notation();
                if !bound.contains(&notation) {
                    bound.push(notation);
                }
            }
        }
    }
    if let Some(key) = bound.pop() {
        return key;
    }
    if let Ok(seq) = KeySequence::parse_with(default_key, registry.leaders()) {
        match registry.resolve_exact(scopes, &seq.0) {
            None => return default_key.to_owned(),
            Some(resolved) if resolved == *action => return default_key.to_owned(),
            Some(_) => return String::new(),
        }
    }
    String::new()
}

#[cfg(test)]
#[path = "keymaps_tests.rs"]
mod tests;
