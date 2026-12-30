//! Built-in default key bindings and which-key group labels.

use super::DefaultBinding;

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
    row(
        "filetype.qf.normal",
        "<Esc>",
        "window.close",
        "Close the list",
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
