//! Runtime `:colorscheme` Ex command and live-preview theme picker host handlers.

use ruvi_modal::COLORSCHEME_COMMAND;

use crate::theme::{load_theme_checked, save_theme_to_config};
use crate::*;

/// Runtime theme state tracked outside [`RuviConfig`].
pub(crate) struct ThemeState {
    /// Name of the theme currently applied (may differ from `config.theme` during session switch).
    pub(crate) active: String,
    /// Saved `(name, UiTheme)` snapshot taken before live preview in the theme picker.
    preview_backup: Option<(String, UiTheme)>,
    /// Set when the theme changed and the terminal frontend needs a full repaint.
    frontend_dirty: bool,
}

impl ThemeState {
    /// Creates theme state initialized to the active theme name.
    pub(crate) fn new(active: impl Into<String>) -> Self {
        Self {
            active: active.into(),
            preview_backup: None,
            frontend_dirty: false,
        }
    }

    /// Snapshots the current theme before opening the live-preview theme picker.
    pub(crate) fn begin_preview(&mut self, current: &UiTheme) {
        self.preview_backup = Some((self.active.clone(), current.clone()));
    }

    /// Updates state after `config.toml` externally changed the theme.
    pub(crate) fn note_reloaded(&mut self, name: &str) {
        name.clone_into(&mut self.active);
        self.preview_backup = None;
    }

    /// Invalidates `frontend` when a theme change requested a full repaint.
    pub(crate) fn flush_frontend<F: Frontend>(&mut self, frontend: &mut F) -> bool {
        if std::mem::take(&mut self.frontend_dirty) {
            frontend.invalidate_all();
            true
        } else {
            false
        }
    }
}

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
        modal.set_status_message(Some(services.colorscheme.active.clone()));
        return;
    }
    let (name, save) = if let Some(after) = rest.strip_prefix("--save ") {
        (after.trim(), true)
    } else {
        (rest, false)
    };
    apply_theme(name, save, modal, config, services);
}

/// Live-previews `name` while the theme picker is open without emitting
/// `PluginEvent::ColorScheme` or touching `config.toml`.
pub(crate) fn preview_theme(
    name: &str,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    if services.colorscheme.preview_backup.is_none() {
        services.colorscheme.begin_preview(&services.theme);
    }
    let themes_dir = services.xdg_paths.as_ref().map(XdgPaths::themes_dir);
    match load_theme_checked(name, themes_dir.as_deref(), config.transparent_background) {
        Ok((theme, warning)) => {
            services.theme = theme;
            services.colorscheme.frontend_dirty = true;
            if warning.is_some() {
                modal.set_status_message(warning);
            }
        }
        Err(err) => {
            modal.set_status_message(Some(err));
        }
    }
}

/// Restores the theme that was active before the theme picker opened.
pub(crate) fn restore_theme(services: &mut RuntimeServices) {
    if let Some((orig_name, orig_theme)) = services.colorscheme.preview_backup.take() {
        services.colorscheme.active = orig_name;
        services.theme = orig_theme;
        services.colorscheme.frontend_dirty = true;
    }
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
                // If confirming a broken theme from the picker, restore the pre-picker theme.
                restore_theme(services);
                modal.show_error(err);
                return;
            }
        };

    services.colorscheme.preview_backup = None;
    name.clone_into(&mut services.colorscheme.active);
    services.theme = theme;
    services.plugin_events.push(PluginEvent::ColorScheme);
    services.colorscheme.frontend_dirty = true;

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
