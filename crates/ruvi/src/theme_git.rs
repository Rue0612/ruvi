//! The Git sign keys of a theme file.

use ruvi_tui::ui::UiTheme;

use super::{ThemeError, ThemeFile, apply_color};

/// Applies the `git_*` colors `file` sets to `theme`.
pub(super) fn apply_git(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    apply_color(
        &mut theme.git.add_fg,
        file.git_add_fg.as_deref(),
        "git_add_fg",
    )?;
    apply_color(
        &mut theme.git.change_fg,
        file.git_change_fg.as_deref(),
        "git_change_fg",
    )?;
    apply_color(
        &mut theme.git.delete_fg,
        file.git_delete_fg.as_deref(),
        "git_delete_fg",
    )
}
