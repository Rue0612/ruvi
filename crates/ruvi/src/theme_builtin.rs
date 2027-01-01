//! Built-in themes. `ruvi-dark` and `ruvi-light` are files like the ones a user
//! writes, inside the executable; `catppuccin-mocha` and `high-contrast` are code.

use ruvi_tui::ui::{Color, UiTheme};

use super::{ThemeError, ThemeFile, apply_theme_file};

/// The theme of a `config.toml` without `theme`, and of one that can't load.
pub const DEFAULT_THEME: &str = RUVI_DARK;
const RUVI_DARK: &str = "ruvi-dark";
const RUVI_LIGHT: &str = "ruvi-light";
const CATPPUCCIN_MOCHA: &str = "catppuccin-mocha";
const HIGH_CONTRAST: &str = "high-contrast";
/// All built-in themes in display order, each with a short description.
pub const BUILTIN_THEMES: &[(&str, &str)] = &[
    (RUVI_DARK, "Built-in · dark on #151515"),
    (RUVI_LIGHT, "Built-in · light on white"),
    (CATPPUCCIN_MOCHA, "Built-in · Catppuccin Mocha"),
    (HIGH_CONTRAST, "Built-in · high contrast"),
];
/// The names [`builtin_theme`] knows, the default first.
pub(super) const BUILT_IN_THEMES: [&str; 4] =
    [RUVI_DARK, RUVI_LIGHT, CATPPUCCIN_MOCHA, HIGH_CONTRAST];
const RUVI_DARK_FILE: &str = include_str!("../assets/themes/ruvi-dark.toml");
const RUVI_LIGHT_FILE: &str = include_str!("../assets/themes/ruvi-light.toml");

const CATPPUCCIN_MOCHA_BASE: Color = Color::Rgb(0x1E, 0x1E, 0x2E);
/// Catppuccin Mocha Surface1 (`#45475A`), the `Folded` background when not transparent.
const CATPPUCCIN_MOCHA_SURFACE1: Color = Color::Rgb(0x45, 0x47, 0x5A);
const HIGH_CONTRAST_BASE: Color = Color::Rgb(0x00, 0x00, 0x00);
/// High-contrast `Folded` background when not transparent.
const HIGH_CONTRAST_FOLDED_BG: Color = Color::Rgb(28, 36, 56);

pub(super) const fn catppuccin_mocha_base() -> Color {
    CATPPUCCIN_MOCHA_BASE
}

/// Returns the built-in `catppuccin-mocha` [`UiTheme`].
///
/// When `transparent_background` is `true`, `bg` and `cmdline_bg` are
/// [`Color::Reset`]; when `false`, both use Mocha Base (`#1E1E2E`). The
/// tabline has its own colors either way, so its tabs read as tabs.
#[must_use]
pub const fn builtin_catppuccin_mocha(transparent_background: bool) -> UiTheme {
    let mut theme = UiTheme::catppuccin_mocha_transparent();
    if !transparent_background {
        theme.bg = CATPPUCCIN_MOCHA_BASE;
        theme.cmdline_bg = CATPPUCCIN_MOCHA_BASE;
        theme.folded_bg = CATPPUCCIN_MOCHA_SURFACE1;
    }
    theme
}

/// Returns the built-in `high-contrast` [`UiTheme`].
///
/// When `transparent_background` is `true`, `bg` and `cmdline_bg` are
/// [`Color::Reset`]; when `false`, both use pure black (`#000000`).
#[must_use]
pub const fn builtin_high_contrast(transparent_background: bool) -> UiTheme {
    let mut theme = UiTheme::high_contrast_transparent();
    if !transparent_background {
        theme.bg = HIGH_CONTRAST_BASE;
        theme.cmdline_bg = HIGH_CONTRAST_BASE;
        theme.folded_bg = HIGH_CONTRAST_FOLDED_BG;
    }
    theme
}

/// Resolves a built-in theme by name.
///
/// `transparent_background` is what the user asked for. With `None`, `ruvi-dark`
/// and `ruvi-light` paint their background, and the others leave the terminal's.
#[must_use]
pub fn builtin_theme(name: &str, transparent_background: Option<bool>) -> Option<UiTheme> {
    let transparent = transparent_background.unwrap_or(true);
    match name {
        RUVI_DARK => theme_from_file(RUVI_DARK_FILE, transparent_background).ok(),
        RUVI_LIGHT => theme_from_file(RUVI_LIGHT_FILE, transparent_background).ok(),
        CATPPUCCIN_MOCHA => Some(builtin_catppuccin_mocha(transparent)),
        HIGH_CONTRAST => Some(builtin_high_contrast(transparent)),
        _ => None,
    }
}

/// The theme a built-in `file` describes. It sets every color, so what it
/// starts from doesn't show.
fn theme_from_file(
    file: &str,
    transparent_background: Option<bool>,
) -> Result<UiTheme, ThemeError> {
    let file: ThemeFile = toml::from_str(file).map_err(|err| ThemeError::Parse {
        name: "built-in".to_owned(),
        reason: err.to_string(),
    })?;
    let mut theme = builtin_catppuccin_mocha(false);
    apply_theme_file(&mut theme, &file)?;
    if transparent_background == Some(true) {
        theme.bg = Color::Reset;
        theme.cmdline_bg = Color::Reset;
    }
    Ok(theme)
}

/// [`DEFAULT_THEME`], as [`builtin_theme`] resolves it.
#[must_use]
pub fn builtin_default(transparent_background: Option<bool>) -> UiTheme {
    builtin_theme(DEFAULT_THEME, transparent_background).unwrap_or_default()
}

/// Resolves a built-in theme by name, falling back to [`DEFAULT_THEME`].
#[must_use]
pub fn builtin_theme_or_default(name: &str, transparent_background: Option<bool>) -> UiTheme {
    let theme = builtin_theme(name, transparent_background)
        .unwrap_or_else(|| builtin_default(transparent_background));
    super::theme_load::for_this_terminal(theme)
}

#[cfg(test)]
#[path = "theme_builtin_tests.rs"]
mod tests;
