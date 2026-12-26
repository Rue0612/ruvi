//! The Git sign colors of a [`super::UiTheme`].

use super::Color;

/// The colors of the Git signs, `git_*` in theme files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitTheme {
    /// Added and untracked lines (`git_add_fg`).
    pub add_fg: Color,
    /// Changed lines (`git_change_fg`).
    pub change_fg: Color,
    /// Where lines were deleted (`git_delete_fg`).
    pub delete_fg: Color,
}

impl GitTheme {
    /// The Git colors of the built-in Catppuccin Mocha theme, those of
    /// catppuccin's gitsigns integration: Green, Yellow and Red.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            add_fg: Color::Rgb(166, 227, 161),
            change_fg: Color::Rgb(249, 226, 175),
            delete_fg: Color::Rgb(243, 139, 168),
        }
    }

    /// The Git colors of the built-in `high-contrast` theme.
    #[must_use]
    pub const fn high_contrast() -> Self {
        Self {
            add_fg: Color::Rgb(80, 250, 123),
            change_fg: Color::Rgb(255, 230, 80),
            delete_fg: Color::Rgb(255, 85, 85),
        }
    }
}
