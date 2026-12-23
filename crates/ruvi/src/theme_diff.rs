//! The diff keys of a theme file.

use ruvi_tui::ui::UiTheme;

use super::{ThemeError, ThemeFile, apply_color};

/// Applies the `diff_*` colors `file` sets to `theme`.
pub(super) fn apply_diff(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    apply_color(
        &mut theme.diff.add_bg,
        file.diff_add_bg.as_deref(),
        "diff_add_bg",
    )?;
    apply_color(
        &mut theme.diff.delete_bg,
        file.diff_delete_bg.as_deref(),
        "diff_delete_bg",
    )?;
    apply_color(
        &mut theme.diff.change_bg,
        file.diff_change_bg.as_deref(),
        "diff_change_bg",
    )?;
    apply_color(
        &mut theme.diff.text_bg,
        file.diff_text_bg.as_deref(),
        "diff_text_bg",
    )?;
    apply_color(
        &mut theme.diff.filler_bg,
        file.diff_filler_bg.as_deref(),
        "diff_filler_bg",
    )
}
