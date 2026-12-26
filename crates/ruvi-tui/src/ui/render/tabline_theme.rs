//! Tabline colors, kept apart from [`super::UiTheme`] so each part of the
//! theme stays small.

use super::Color;

/// Colors of the tabline (Neovim's `TabLine`, `TabLineSel` and `TabLineFill`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TablineTheme {
    /// Inactive tabline text foreground color.
    pub fg: Color,
    /// Inactive tabline background color (`Color::Reset` preserves terminal transparency).
    pub bg: Color,
    /// Active tabline tab foreground color.
    pub active_fg: Color,
    /// Active tabline tab background color.
    pub active_bg: Color,
    /// Tabline background between and after the tabs (`Color::Reset` keeps
    /// transparency).
    pub fill_bg: Color,
    /// Tabline window-count color (Neovim's `Title`).
    pub count_fg: Color,
    /// Color of the count of tabs hidden past each end of the row, on `fill_bg`.
    pub hidden_fg: Color,
    /// Color of the mark (`┃`) before the current tab's label.
    pub indicator_fg: Color,
    /// Color of the mark (`┃`) before every other tab's label.
    pub inactive_indicator_fg: Color,
    /// Background of a tab under the mouse that is not the current tab.
    pub hover_bg: Color,
    /// Color of a tab's close icon.
    pub close_fg: Color,
}

impl TablineTheme {
    /// The Catppuccin Mocha tabline colors.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            fg: Color::Rgb(127, 132, 156),                    // Overlay1 #7F849C
            bg: Color::Rgb(24, 24, 37),                       // Mantle #181825
            active_fg: Color::Rgb(205, 214, 244),             // Text #CDD6F4
            active_bg: Color::Rgb(69, 71, 90),                // Surface1 #45475A
            fill_bg: Color::Rgb(17, 17, 27),                  // Crust #11111B
            count_fg: Color::Rgb(137, 180, 250),              // Blue #89B4FA (Title)
            hidden_fg: Color::Rgb(137, 180, 250),             // Blue #89B4FA
            indicator_fg: Color::Rgb(137, 180, 250),          // Blue #89B4FA
            inactive_indicator_fg: Color::Rgb(108, 112, 134), // Overlay0 #6C7086
            hover_bg: Color::Rgb(49, 50, 68),                 // Surface0 #313244
            close_fg: Color::Rgb(205, 214, 244),              // Text #CDD6F4
        }
    }
}
