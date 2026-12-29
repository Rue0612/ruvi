//! Built-in themes (`catppuccin-mocha` and `high-contrast`).

use ruvi_tui::ui::{Color, UiTheme};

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

/// Resolves a built-in theme by name (`"catppuccin-mocha"` or `"high-contrast"`).
#[must_use]
pub fn builtin_theme(name: &str, transparent_background: bool) -> Option<UiTheme> {
    match name {
        "catppuccin-mocha" => Some(builtin_catppuccin_mocha(transparent_background)),
        "high-contrast" => Some(builtin_high_contrast(transparent_background)),
        _ => None,
    }
}

/// Resolves a built-in theme by name, falling back to `catppuccin-mocha`.
#[must_use]
pub fn builtin_theme_or_default(name: &str, transparent_background: bool) -> UiTheme {
    let theme = builtin_theme(name, transparent_background)
        .unwrap_or_else(|| builtin_catppuccin_mocha(transparent_background));
    super::theme_load::for_this_terminal(theme)
}
