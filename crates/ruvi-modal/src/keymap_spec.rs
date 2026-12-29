//! Named actions, the built-in default key table, and the one code path that
//! binds keys, used for both the defaults and the user's `[keymaps]`.
//!
//! A binding names a *context* (where it is active), the keys, and an *action
//! name* (what it does). The names are stable, dotted and documented in
//! `:help config`; a plugin or feature command is named by its command id
//! (`picker.files`), and `":write"` runs an Ex command.
//!
//! Contexts (the same words the `[keymaps]` section of `config.toml` uses):
//!
//! | Context | Active |
//! | --- | --- |
//! | `normal`, `insert`, `command`, `operator_pending`, `select` | in that mode, in every buffer |
//! | `visual` | in every Visual mode (`v`, `V`, `<C-v>`) |
//! | `filetype.<ft>.<mode>` | in `<mode>` (as above) in buffers of that filetype |
//! | a popup name (`file_tree`) | while that popup has focus |
//! | `map` | in the map tab of a flow (Normal mode, key layer or filetype [`MAP_FILETYPE`]) |
//! | `map_edit` | while editing a node's code in the map tab (Normal mode, key layer [`MAP_EDIT_FILETYPE`]) |
//! | `chat` | in a plugin's chat tab (Normal mode, filetype [`CHAT_FILETYPE`]) |
//! | `home` | in a plugin's home tab (Normal mode, filetype [`HOME_FILETYPE`]) |

use compact_str::CompactString;
use ruvi_core::editor::FloatId;

use crate::actions::{
    Action, Direction, ExCommand, Mode, OperatorKind, OperatorTarget, VisualKind,
};
use crate::scopes::{KeyScope, KeySequence, KeymapRegistry};

/// The context of the keys of a flow's map tab (decision 0031).
pub const MAP_CONTEXT: &str = "map";
/// The filetype of the empty buffer a map tab's window shows, so the keys
/// of [`MAP_CONTEXT`] are active there and nowhere else.
pub const MAP_FILETYPE: &str = "ruvi-map";
/// The context of the keys kept while editing a node's code in the map tab.
pub const MAP_EDIT_CONTEXT: &str = "map_edit";
/// The key layer of the map tab's window while its code is edited, so the
/// keys of [`MAP_EDIT_CONTEXT`] are active there and nowhere else.
pub const MAP_EDIT_FILETYPE: &str = "ruvi-map-edit";
/// The context of the keys of a plugin's chat tab (decision 0032).
pub const CHAT_CONTEXT: &str = "chat";
/// The filetype of the empty buffer a chat tab's window shows, so the keys
/// of [`CHAT_CONTEXT`] are active there and nowhere else.
pub const CHAT_FILETYPE: &str = "ruvi-chat";
/// The context of the keys of a plugin's home tab (decision 0041).
pub const HOME_CONTEXT: &str = "home";
/// The filetype of the empty buffer a home tab's window shows, so the keys
/// of [`HOME_CONTEXT`] are active there and nowhere else.
pub const HOME_FILETYPE: &str = "ruvi-home-tab";

/// One row of a default key table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefaultBinding {
    /// Where the key is active (see the module docs).
    pub context: &'static str,
    /// Key notation (`<leader>sf`, `<C-Left>`).
    pub keys: &'static str,
    /// Action name or command id.
    pub action: &'static str,
    /// Text shown by which-key and `:help keymaps`.
    pub desc: &'static str,
}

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

/// Default keys of the editing core, the only place they are written down.
pub const BUILTIN_DEFAULTS: &[DefaultBinding] = &[
    row(
        "normal",
        "<Esc>",
        "search.clear_highlight",
        "Clear search highlight",
    ),
    row(
        "normal",
        "<leader>q",
        "diagnostics.to_loclist",
        "Open diagnostic [Q]uickfix list",
    ),
    row("normal", "<leader>k", "tab.pin", "[K]eep this tab"),
    row("normal", "<leader>uw", "wrap.toggle", "Toggle line wrap"),
    row("normal", "<leader>z", "fold.toggle", "Toggle [Z]fold"),
    row("normal", "<leader>Z", "fold.close_all", "Close all folds"),
    row("normal", "<leader>O", "fold.open_all", "Open all folds"),
    row(
        "normal",
        "<C-Left>",
        "window.focus_left",
        "Focus left window",
    ),
    row(
        "normal",
        "<C-Down>",
        "window.focus_down",
        "Focus lower window",
    ),
    row("normal", "<C-Up>", "window.focus_up", "Focus upper window"),
    row(
        "normal",
        "<C-Right>",
        "window.focus_right",
        "Focus right window",
    ),
    row(
        "normal",
        "<S-Tab>",
        "window.switch_recent",
        "Switch to the previous window",
    ),
    row("normal", "<C-z>", "editor.suspend", "Suspend editor"),
    row(
        "visual",
        "<C-Left>",
        "window.focus_left",
        "Focus left window",
    ),
    row(
        "visual",
        "<C-Down>",
        "window.focus_down",
        "Focus lower window",
    ),
    row("visual", "<C-Up>", "window.focus_up", "Focus upper window"),
    row(
        "visual",
        "<C-Right>",
        "window.focus_right",
        "Focus right window",
    ),
    row(
        "filetype.qf.normal",
        "<CR>",
        "quickfix.select",
        "Jump to quickfix/location entry",
    ),
];

/// Which-key group names of the editing core (`prefix`, `label`).
pub const BUILTIN_GROUPS: &[(&str, &str)] = &[
    ("<leader>s", "[S]earch"),
    ("<leader>t", "[T]erminal"),
    ("<leader>o", "[O]pencode"),
    ("<leader>a", "[A]ntigravity"),
    ("<leader>u", "[U]I toggle"),
    ("gr", "LSP Actions"),
];

/// Name that binds a key to nothing (it also disables a built-in key).
pub const NOP_NAME: &str = "none";

/// Names of the built-in actions a key can be bound to.
#[must_use]
pub fn action_names() -> Vec<(&'static str, Action)> {
    vec![
        (NOP_NAME, Action::NoOp),
        ("search.clear_highlight", Action::ClearSearchHighlight),
        ("diagnostics.to_loclist", Action::DiagnosticsToLoclist),
        ("diagnostics.float", Action::OpenDiagnosticFloat),
        (
            "git.next_change",
            Action::JumpDiffHunk {
                forward: true,
                count: 1,
            },
        ),
        (
            "git.prev_change",
            Action::JumpDiffHunk {
                forward: false,
                count: 1,
            },
        ),
        ("quickfix.select", Action::QuickfixSelectCurrent),
        ("wrap.toggle", Action::ToggleWrap),
        ("fold.toggle", Action::FoldToggle(1)),
        ("fold.open", Action::FoldOpen(1)),
        ("fold.close", Action::FoldClose(1)),
        ("fold.open_all", Action::FoldOpenAll),
        ("fold.close_all", Action::FoldCloseAll),
        ("window.focus_left", Action::FocusWindow(Direction::Left)),
        ("window.focus_down", Action::FocusWindow(Direction::Down)),
        ("window.focus_up", Action::FocusWindow(Direction::Up)),
        ("window.focus_right", Action::FocusWindow(Direction::Right)),
        ("window.close", Action::CloseWindow),
        ("window.only", Action::OnlyWindow),
        ("window.equalize", Action::EqualizeWindows),
        ("window.switch_recent", Action::SwitchRecentWindow),
        ("tab.pin", Action::PinTab),
        ("tab.next", Action::NextTab(1)),
        ("tab.prev", Action::PrevTab(1)),
        ("scroll.center", Action::ScrollCursorCenter),
        ("scroll.top", Action::ScrollCursorTop),
        ("scroll.bottom", Action::ScrollCursorBottom),
        ("scroll.half_down", Action::ScrollHalfDown(None)),
        ("scroll.half_up", Action::ScrollHalfUp(None)),
        ("scroll.page_down", Action::ScrollPageDown(1)),
        ("scroll.page_up", Action::ScrollPageUp(1)),
        ("edit.undo", Action::Undo(1)),
        ("edit.redo", Action::Redo(1)),
        ("editor.write", Action::Write(None)),
        ("editor.quit", Action::Quit),
        ("editor.suspend", Action::Suspend),
        ("mode.command", Action::EnterCommand),
        (
            "cmdline.complete_next",
            Action::CommandComplete {
                next: true,
                history_fallback: false,
            },
        ),
        (
            "cmdline.complete_prev",
            Action::CommandComplete {
                next: false,
                history_fallback: false,
            },
        ),
        (
            "cmdline.complete_next_or_history",
            Action::CommandComplete {
                next: true,
                history_fallback: true,
            },
        ),
        (
            "cmdline.complete_prev_or_history",
            Action::CommandComplete {
                next: false,
                history_fallback: true,
            },
        ),
        ("cmdline.complete_dismiss", Action::CommandCompleteDismiss),
        ("mode.visual", Action::EnterVisual(VisualKind::Char)),
        ("mode.visual_line", Action::EnterVisual(VisualKind::Line)),
    ]
    .into_iter()
    .chain(edit_action_names())
    .collect()
}

fn edit_action_names() -> [(&'static str, Action); 3] {
    [
        (
            "edit.yank",
            Action::ApplyOperator {
                op: OperatorKind::Yank,
                register: None,
                count: 1,
                target: OperatorTarget::VisualSelection,
            },
        ),
        (
            "edit.cut",
            Action::ApplyOperator {
                op: OperatorKind::Delete,
                register: None,
                count: 1,
                target: OperatorTarget::VisualSelection,
            },
        ),
        (
            "edit.paste",
            Action::Paste {
                register: None,
                after: true,
                count: 1,
            },
        ),
    ]
}

/// The built-in action called `name`.
#[must_use]
pub fn action_from_name(name: &str) -> Option<Action> {
    action_names()
        .into_iter()
        .find_map(|(n, a)| (n == name).then_some(a))
}

/// The name of a built-in `action`, or the command id of a custom one.
#[must_use]
pub fn name_of_action(action: &Action) -> Option<String> {
    match action {
        Action::Custom(id) => Some(id.as_str().to_owned()),
        other => action_names()
            .into_iter()
            .find_map(|(n, a)| (a == *other).then(|| n.to_owned())),
    }
}

/// How the host tells popup names (`file_tree`) and command ids apart from typos.
pub struct BindEnv<'a> {
    /// The float that a popup context name refers to.
    pub popup: &'a dyn Fn(&str) -> Option<FloatId>,
    /// Whether `id` is a command some feature handles. `None` accepts any id
    /// (used for the default tables, which define the ids).
    pub is_command: Option<&'a dyn Fn(&str) -> bool>,
}

/// What a key does once bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding<'a> {
    /// Remove the key from the context (and disable a built-in key there).
    Unmap,
    /// Run an action by name, with an optional description.
    To {
        /// Action name, command id, or `":ex command"`.
        action: &'a str,
        /// Text for which-key (the default's text when `None`).
        desc: Option<&'a str>,
    },
}

fn mode_by_name(name: &str) -> Option<Vec<Mode>> {
    Some(match name {
        "normal" => vec![Mode::Normal],
        "insert" => vec![Mode::Insert],
        "command" => vec![Mode::Command],
        "operator_pending" => vec![Mode::OperatorPending],
        "select" => vec![Mode::Select],
        "visual" => vec![
            Mode::Visual(VisualKind::Char),
            Mode::Visual(VisualKind::Line),
            Mode::Visual(VisualKind::Block),
        ],
        _ => return None,
    })
}

/// The scopes a context name stands for.
///
/// # Errors
/// Fails with a message naming the valid contexts when `context` is unknown.
pub fn context_scopes(context: &str, env: &BindEnv<'_>) -> Result<Vec<KeyScope>, String> {
    if let Some(modes) = mode_by_name(context) {
        return Ok(modes.into_iter().map(KeyScope::Global).collect());
    }
    let layer = match context {
        MAP_CONTEXT => Some(MAP_FILETYPE),
        MAP_EDIT_CONTEXT => Some(MAP_EDIT_FILETYPE),
        CHAT_CONTEXT => Some(CHAT_FILETYPE),
        HOME_CONTEXT => Some(HOME_FILETYPE),
        _ => None,
    };
    if let Some(filetype) = layer {
        return Ok(vec![KeyScope::ModeFiletype {
            mode: Mode::Normal,
            filetype: CompactString::from(filetype),
        }]);
    }
    if let Some(rest) = context.strip_prefix("filetype.") {
        let (ft, mode) = rest.rsplit_once('.').ok_or_else(|| {
            format!("filetype context `{context}` needs a mode: `filetype.<ft>.<mode>`")
        })?;
        let modes =
            mode_by_name(mode).ok_or_else(|| format!("unknown mode `{mode}` in `{context}`"))?;
        return Ok(modes
            .into_iter()
            .map(|mode| KeyScope::ModeFiletype {
                mode,
                filetype: CompactString::from(ft),
            })
            .collect());
    }
    (env.popup)(context)
        .map(|id| vec![KeyScope::Popup(id)])
        .ok_or_else(|| format!("unknown keymap context `{context}`"))
}

/// The action `name` stands for.
///
/// # Errors
/// Fails when `name` is no built-in action, no known command id and no valid
/// Ex command.
pub fn resolve_action(name: &str, env: &BindEnv<'_>) -> Result<Action, String> {
    if let Some(action) = action_from_name(name) {
        return Ok(action);
    }
    if let Some(ex) = name.strip_prefix(':') {
        let cmd = ExCommand::parse(ex).map_err(|e| format!("bad Ex command `{name}`: {e}"))?;
        if cmd.runs_program() {
            return Err(format!(
                "`{name}` runs a program, which only a line typed at the : prompt may do"
            ));
        }
        return cmd
            .to_action()
            .ok_or_else(|| format!("`{name}` cannot be bound to a key"));
    }
    if env.is_command.is_none_or(|known| known(name)) {
        return Ok(Action::Custom(crate::actions::CommandId::new(name)));
    }
    Err(format!("unknown action `{name}`"))
}

/// Binds (or unbinds) `keys` in `context`.
///
/// # Errors
/// Fails with a message for the user when the context, the keys or the action
/// is not valid; nothing is changed then.
pub fn bind(
    registry: &mut KeymapRegistry,
    context: &str,
    keys: &str,
    binding: Binding<'_>,
    env: &BindEnv<'_>,
) -> Result<(), String> {
    let scopes = context_scopes(context, env)?;
    let seq = KeySequence::parse_with(keys, registry.leaders())
        .map_err(|e| format!("bad keys `{keys}`: {e}"))?;
    if seq.is_empty() {
        return Err("empty key sequence".to_owned());
    }
    match binding {
        Binding::Unmap => {
            let mut removed = false;
            for scope in &scopes {
                removed |= registry.unbind(scope, &seq).is_some();
            }
            // Nothing to remove (a built-in key), or a filetype context that
            // must hide a global key: bind the key to nothing.
            if !removed || context.starts_with("filetype.") {
                for scope in scopes {
                    registry.bind(scope, seq.clone(), Action::NoOp, "Disabled");
                }
            }
        }
        Binding::To { action, desc } => {
            let resolved = resolve_action(action, env)?;
            let desc = desc.map_or_else(
                || {
                    registry
                        .all_entries()
                        .into_iter()
                        .find(|(_, e)| e.action == resolved)
                        .map_or_else(|| action.to_owned(), |(_, e)| e.description.to_string())
                },
                str::to_owned,
            );
            for scope in scopes {
                registry.bind(scope, seq.clone(), resolved.clone(), desc.as_str());
            }
        }
    }
    Ok(())
}

/// Registers a default key table.
///
/// # Panics
/// On a row that is not valid: the tables are part of the program and tests
/// check every one of them.
pub fn register_defaults(
    registry: &mut KeymapRegistry,
    table: &[DefaultBinding],
    env: &BindEnv<'_>,
) {
    for d in table {
        if let Err(e) = bind(
            registry,
            d.context,
            d.keys,
            Binding::To {
                action: d.action,
                desc: Some(d.desc),
            },
            env,
        ) {
            panic!("invalid default key {} {}: {e}", d.context, d.keys);
        }
    }
}

/// Sets the which-key group names of `groups`.
///
/// # Panics
/// On a prefix that is not valid key notation.
pub fn register_groups(registry: &mut KeymapRegistry, groups: &[(&str, &str)]) {
    for (prefix, label) in groups {
        registry
            .set_group_label(prefix, *label)
            .expect("built-in group notation must be valid");
    }
}

#[cfg(test)]
#[path = "keymap_spec_tests.rs"]
mod tests;
