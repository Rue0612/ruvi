//! The theme on the screen: the one in `config.toml`, the one just chosen in
//! `<leader>st`, which Ruvi writes there, or the one that list shows for a
//! moment.

use crate::config::save_theme;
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
    /// The name chosen in the list, until Ruvi reads it in `config.toml`. It
    /// stays when that file can't be written.
    chosen: Option<String>,
    preview: Option<Preview>,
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
        }
    }

    /// The theme to draw with.
    pub(crate) fn current(&self) -> &UiTheme {
        let preview = self.preview.as_ref();
        preview.and_then(|p| p.theme.as_ref()).unwrap_or(&self.used)
    }

    /// The name of the theme in use.
    fn name<'a>(&'a self, config: &'a RuviConfig) -> &'a str {
        self.chosen.as_deref().unwrap_or(&config.theme)
    }

    /// Goes back to the theme `config.toml` names.
    pub(crate) fn forget_choice(&mut self) {
        self.chosen = None;
    }

    /// Whether `config.toml` now names the chosen theme, which is in use
    /// already. The choice is then the file's.
    pub(crate) fn take_saved_choice(&mut self, saved: &str) -> bool {
        let same = self.chosen.as_deref() == Some(saved);
        if same {
            self.forget_choice();
        }
        same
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

/// Uses the theme `name` and writes it in `config.toml`. When that fails, it
/// is in use until Ruvi closes.
pub(crate) fn choose(
    name: &str,
    config: &RuviConfig,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    match load(name, config, services) {
        Ok((theme, warning)) => {
            let themes = &mut services.theme;
            themes.used = theme;
            themes.preview = None;
            themes.chosen = (name != config.theme).then(|| name.to_owned());
            services.plugin_events.push(PluginEvent::ColorScheme);
            let paths = services.xdg_paths.as_ref();
            let saved = paths.map_or(Ok(false), |paths| save_theme(&paths.config_file(), name));
            let message = match saved {
                Ok(true) => format!("Theme {name}, saved in config.toml"),
                Ok(false) => format!("Theme {name}"),
                Err(reason) => {
                    modal.show_error(format!(
                        "Theme {name} until Ruvi closes: can't save config.toml: {reason}"
                    ));
                    return;
                }
            };
            modal.set_status_message(Some(warning.unwrap_or(message)));
        }
        Err(reason) => modal.show_error(format!("theme `{name}`: {reason}")),
    }
}

#[cfg(test)]
#[path = "theme_choice_tests.rs"]
mod tests;
