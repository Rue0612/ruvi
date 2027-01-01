//! The theme on the screen: the one in `config.toml`, the one chosen in
//! `<leader>st` until Ruvi closes, or the one that list shows for a moment.

use crate::features::picker::{ListItem, Picker};
use crate::theme::{
    builtin_theme_or_default, load_for_terminal, load_theme_or_default, theme_names,
};
use crate::*;

/// What is shown beside a theme that comes with Ruvi.
const BUILT_IN: &str = "built in";
/// What is shown beside a theme of the user's own folder.
const OWN: &str = "yours";
/// What is shown beside a theme that can't load: the reason is too long for it.
const BROKEN: &str = "can't load, Enter says why";
/// Added to the theme in use.
const IN_USE: &str = ", in use";

/// The themes of a running Ruvi.
pub(crate) struct Themes {
    /// The theme in use, which a preview never changes.
    used: UiTheme,
    /// The name chosen in the list, over the one in `config.toml`.
    chosen: Option<String>,
    preview: Option<Preview>,
    /// Set when the theme changed and the terminal frontend needs a full repaint.
    frontend_dirty: bool,
}

/// The theme selected in the list, while the list is open.
struct Preview {
    name: String,
    /// `None` when it can't load.
    theme: Option<UiTheme>,
}

impl Themes {
    pub(crate) const fn new(used: UiTheme) -> Self {
        Self {
            used,
            chosen: None,
            preview: None,
            frontend_dirty: false,
        }
    }

    /// The theme to draw with.
    pub(crate) fn current(&self) -> &UiTheme {
        let preview = self.preview.as_ref();
        preview.and_then(|p| p.theme.as_ref()).unwrap_or(&self.used)
    }

    /// The name of the theme in use.
    pub(crate) fn name<'a>(&'a self, config: &'a RuviConfig) -> &'a str {
        self.chosen.as_deref().unwrap_or(&config.theme)
    }

    /// Replaces the active theme for the session and clears any live preview.
    pub(crate) fn set_used(&mut self, name: &str, theme: UiTheme, config: &RuviConfig) {
        self.used = theme;
        self.preview = None;
        self.chosen = (name != config.theme).then(|| name.to_owned());
        self.frontend_dirty = true;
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

    /// Goes back to the theme `config.toml` names.
    pub(crate) fn forget_choice(&mut self) {
        self.chosen = None;
    }

    /// Loads the theme in use again. Returns the line to show when it fell
    /// back to another or its plugin colors are incomplete.
    pub(crate) fn reload(
        &mut self,
        config: &RuviConfig,
        paths: Option<&XdgPaths>,
    ) -> Option<String> {
        let name = self.name(config);
        let transparent = config.transparent_background;
        let (used, warning) = match paths {
            Some(paths) => load_theme_or_default(name, &paths.themes_dir(), transparent),
            None => (builtin_theme_or_default(name, transparent), None),
        };
        self.used = used;
        // A file of the selected theme may be what changed.
        self.preview = None;
        warning
    }
}

/// The themes to choose from, and the row of the one in use.
pub(crate) fn items(services: &RuntimeServices, config: &RuviConfig) -> (Vec<ListItem>, usize) {
    let dir = services.xdg_paths.as_ref().map(XdgPaths::themes_dir);
    let used = services.theme.name(config);
    let names = theme_names(dir.as_deref());
    let row = names.iter().position(|theme| theme.name == used);
    let items = names
        .into_iter()
        .map(|theme| {
            let origin = if theme.own { OWN } else { BUILT_IN };
            let in_use = if theme.name == used { IN_USE } else { "" };
            ListItem {
                about: format!("{origin}{in_use}"),
                request: HostRequest::UseTheme(theme.name.clone()),
                name: theme.name,
            }
        })
        .collect();
    (items, row.unwrap_or(0))
}

fn load(
    name: &str,
    config: &RuviConfig,
    services: &RuntimeServices,
) -> Result<(UiTheme, Option<String>), String> {
    let dir = services.xdg_paths.as_ref().map(XdgPaths::themes_dir);
    load_for_terminal(name, dir.as_deref(), config.transparent_background)
}

/// Shows the theme selected in the list, or the one in use once it closed.
pub(crate) fn follow(config: &RuviConfig, services: &mut RuntimeServices) {
    let picker = services.plugins.get::<Picker>();
    let Some(name) = picker.and_then(Picker::selected_theme).map(str::to_owned) else {
        services.theme.preview = None;
        return;
    };
    let shown = services.theme.preview.as_ref();
    if shown.is_some_and(|preview| preview.name == name) {
        return;
    }
    let theme = load(&name, config, services).ok().map(|(theme, _)| theme);
    if theme.is_none()
        && let Some(picker) = services.plugins.get_mut::<Picker>()
    {
        picker.describe_selected(BROKEN.to_owned());
    }
    services.theme.preview = Some(Preview { name, theme });
}

/// Uses the theme `name` until Ruvi closes or `config.toml` names another.
pub(crate) fn choose(
    name: &str,
    config: &RuviConfig,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    match load(name, config, services) {
        Ok((theme, warning)) => {
            let themes = &mut services.theme;
            themes.set_used(name, theme, config);
            let message = if themes.chosen.is_some() {
                format!(
                    "Theme {name} until Ruvi closes. To keep it: theme = {name:?} in config.toml"
                )
            } else {
                format!("Theme {name}")
            };
            modal.set_status_message(Some(warning.unwrap_or(message)));
            services.plugin_events.push(PluginEvent::ColorScheme);
        }
        Err(reason) => modal.show_error(format!("theme `{name}`: {reason}")),
    }
}

#[cfg(test)]
#[path = "theme_choice_tests.rs"]
mod tests;
