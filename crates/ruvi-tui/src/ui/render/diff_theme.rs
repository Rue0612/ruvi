//! The diff colors of a [`super::UiTheme`].

use super::Color;

/// The colors of a diff, `diff_*` in theme files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffTheme {
    /// Added line background (`diff_add_bg`).
    pub add_bg: Color,
    /// Deleted line background (`diff_delete_bg`).
    pub delete_bg: Color,
    /// Modified line background (`diff_change_bg`).
    pub change_bg: Color,
    /// Changed byte span inside a modified line (`diff_text_bg`).
    pub text_bg: Color,
    /// The empty rows that keep the two sides of a diff aligned
    /// (`diff_filler_bg`): a quiet band, so a gap never reads as removed
    /// lines.
    pub filler_bg: Color,
}

impl DiffTheme {
    /// The diff colors of the built-in Catppuccin Mocha theme.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            add_bg: Color::Rgb(36, 56, 48),
            delete_bg: Color::Rgb(62, 35, 45),
            change_bg: Color::Rgb(42, 46, 68),
            text_bg: Color::Rgb(68, 76, 112),
            filler_bg: Color::Rgb(42, 43, 60), // Between Base and Surface0
        }
    }
}
