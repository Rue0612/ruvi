//! Runtime `:colorscheme` Ex command and `config.toml` theme persistence handlers.

use ruvi_modal::COLORSCHEME_COMMAND;

use crate::theme::{load_theme_checked, save_theme_to_config};
use crate::*;

/// Whether `cmd` is a `:colorscheme` command emitted by `ruvi-modal`.
pub(crate) fn is_command(cmd: &str) -> bool {
    cmd == COLORSCHEME_COMMAND
        || cmd
            .strip_prefix(COLORSCHEME_COMMAND)
            .is_some_and(|rest| rest.starts_with(' '))
}

/// Runs `:colorscheme`, `:colorscheme <name>`, or `:colorscheme --save <name>`.
pub(crate) fn run_command(
    cmd: &str,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    let rest = cmd.strip_prefix(COLORSCHEME_COMMAND).map_or("", str::trim);
    if rest.is_empty() {
        modal.set_status_message(Some(services.theme.name(config).to_owned()));
        return;
    }
    let (name, save) = if let Some(after) = rest.strip_prefix("--save ") {
        (after.trim(), true)
    } else {
        (rest, false)
    };
    apply_theme(name, save, modal, config, services);
}

/// Applies `name` for the current session and optionally persists `theme = "<name>"`
/// in `config.toml`.
pub(crate) fn apply_theme(
    name: &str,
    save: bool,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    let themes_dir = services.xdg_paths.as_ref().map(XdgPaths::themes_dir);
    let (theme, warning) =
        match load_theme_checked(name, themes_dir.as_deref(), config.transparent_background) {
            Ok(loaded) => loaded,
            Err(err) => {
                modal.show_error(err);
                return;
            }
        };

    services.theme.set_used(name, theme, config);
    services.plugin_events.push(PluginEvent::ColorScheme);

    if save {
        let Some(paths) = services.xdg_paths.clone() else {
            modal.show_error("Theme applied, but no config folder on this system".to_owned());
            return;
        };
        if let Err(err) = save_theme_to_config(&paths.config_file(), name) {
            modal.show_error(format!(
                "Theme applied, but could not save config.toml: {err}"
            ));
            return;
        }
        services.config_reload.note_saved_theme(name);
        let msg = warning.unwrap_or_else(|| format!("Theme saved: {name}"));
        modal.set_status_message(Some(msg));
    } else if let Some(warning) = warning {
        modal.set_status_message(Some(warning));
    } else {
        modal.set_status_message(Some(format!("Theme: {name}")));
    }
}

#[cfg(test)]
#[path = "colorscheme_tests.rs"]
mod tests;
