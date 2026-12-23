//! Loading a theme by name, with the line to show for incomplete plugin
//! colors (decision 0033).

use std::path::Path;

use ruvi_tui::ui::UiTheme;

use super::{ThemeError, builtin_catppuccin_mocha, load_theme_recursive, theme_plugin};

/// Loads `name` from `themes_dir` (or built-in `catppuccin-mocha`), resolving `inherits` chains
/// with cycle detection.
pub fn load_theme(
    name: &str,
    themes_dir: &Path,
    transparent_background: bool,
) -> Result<UiTheme, ThemeError> {
    load_theme_reporting(name, themes_dir, transparent_background).map(|(theme, _)| theme)
}

/// [`load_theme`], with the line naming incomplete plugin colors (decision 0033).
pub fn load_theme_reporting(
    name: &str,
    themes_dir: &Path,
    transparent_background: bool,
) -> Result<(UiTheme, Option<String>), ThemeError> {
    let mut theme =
        load_theme_recursive(name, themes_dir, transparent_background, &mut Vec::new())?;
    let warning = theme_plugin::drop_incomplete(&mut theme, name);
    Ok((theme, warning))
}

/// Loads `name` from `themes_dir` with the line to show for it, logging a warning and falling
/// back to built-in `catppuccin-mocha` on error.
#[must_use]
pub fn load_theme_or_default(
    name: &str,
    themes_dir: &Path,
    transparent_background: bool,
) -> (UiTheme, Option<String>) {
    match load_theme_reporting(name, themes_dir, transparent_background) {
        Ok(loaded) => loaded,
        Err(err) => {
            tracing::warn!(theme = %name, "failed to load theme (falling back to catppuccin-mocha): {err}");
            (builtin_catppuccin_mocha(transparent_background), None)
        }
    }
}
