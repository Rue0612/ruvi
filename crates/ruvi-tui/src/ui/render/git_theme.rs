//! The Git sign colors of a [`super::UiTheme`].

use super::Color;

/// The colors of the Git signs, `git_*` in theme files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitTheme {
    /// Added lines, and new files in the file tree (`git_add_fg`).
    pub added: Color,
    /// Changed lines (`git_change_fg`).
    pub changed: Color,
    /// Where lines were deleted (`git_delete_fg`).
    pub deleted: Color,
}

impl GitTheme {
    /// The Git colors of the built-in Catppuccin Mocha theme, those of
    /// catppuccin's gitsigns integration: Green, Yellow and Red.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            added: Color::Rgb(166, 227, 161),
            changed: Color::Rgb(249, 226, 175),
            deleted: Color::Rgb(243, 139, 168),
        }
    }

    /// The Git colors of the built-in `high-contrast` theme.
    #[must_use]
    pub const fn high_contrast() -> Self {
        Self {
            added: Color::Rgb(80, 250, 123),
            changed: Color::Rgb(255, 230, 80),
            deleted: Color::Rgb(255, 85, 85),
        }
    }
}
