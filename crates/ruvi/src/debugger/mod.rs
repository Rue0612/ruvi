//! The debugger's keys and screens (`:help debug`, decision 0059).

pub mod form;

use ruvi_core::editor::EditorState;
use ruvi_modal::ModalEngine;
use ruvi_modal::keymap_spec::DefaultBinding;

use crate::plugin::PluginHost;

const TOGGLE_BREAKPOINT: &str = "debug.toggle_breakpoint";
const EDIT_BREAKPOINT: &str = "debug.edit_breakpoint";

const fn key(keys: &'static str, action: &'static str, desc: &'static str) -> DefaultBinding {
    DefaultBinding {
        context: "normal",
        keys,
        action,
        desc,
    }
}

/// Default keys. Rue's Neovim has them under `<leader>b` and `<leader>B`.
pub(crate) const KEYS: &[DefaultBinding] = &[
    key(
        "<leader>db",
        TOGGLE_BREAKPOINT,
        "[D]ebug: toggle [B]reakpoint",
    ),
    key(
        "<leader>dB",
        EDIT_BREAKPOINT,
        "[D]ebug: [B]reakpoint with a condition or message",
    ),
];
/// Which-key name of the keys.
pub(crate) const GROUPS: &[(&str, &str)] = &[("<leader>d", "[D]ebug")];

const NO_FILE: &str = "Save this text to a file to set a breakpoint";

/// Whether `id` is one of the commands of [`KEYS`].
#[must_use]
pub(crate) fn is_command(id: &str) -> bool {
    KEYS.iter().any(|key| key.action == id)
}

/// Runs command `id`.
pub(crate) fn run_command(
    id: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    plugins: &mut PluginHost,
) {
    if !editor.takes_breakpoints(editor.active_buffer_id()) {
        modal.set_status_message(Some(NO_FILE.to_owned()));
    } else if id == TOGGLE_BREAKPOINT {
        editor.toggle_breakpoint();
    } else if plugins.load(form::PLUGIN_NAME)
        && let Some(form) = plugins.get_mut::<form::BreakpointForm>()
    {
        form.open(editor);
    }
}

#[cfg(test)]
mod tests;
