//! The tabline keys of a theme file.

use ruvi_tui::ui::UiTheme;

use super::{ThemeError, ThemeFile, apply_color};

/// Applies the `tabline_*` colors `file` sets to `theme`.
pub(super) fn apply_tabline(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    apply_color(
        &mut theme.tabline_fg,
        file.tabline_fg.as_deref(),
        "tabline_fg",
    )?;
    apply_color(
        &mut theme.tabline_bg,
        file.tabline_bg.as_deref(),
        "tabline_bg",
    )?;
    apply_color(
        &mut theme.tabline_active_fg,
        file.tabline_active_fg.as_deref(),
        "tabline_active_fg",
    )?;
    apply_color(
        &mut theme.tabline_active_bg,
        file.tabline_active_bg.as_deref(),
        "tabline_active_bg",
    )?;
    apply_color(
        &mut theme.tabline_fill_bg,
        file.tabline_fill_bg.as_deref(),
        "tabline_fill_bg",
    )?;
    apply_color(
        &mut theme.tabline_count_fg,
        file.tabline_count_fg.as_deref(),
        "tabline_count_fg",
    )?;
    apply_color(
        &mut theme.tabline_indicator_fg,
        file.tabline_indicator_fg.as_deref(),
        "tabline_indicator_fg",
    )
}
