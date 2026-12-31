//! The tabline keys of a theme file.

use ruvi_tui::ui::UiTheme;

use super::{ThemeError, ThemeFile, apply_color};

/// Applies the `tabline_*` colors `file` sets to `theme`.
pub(super) fn apply_tabline(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    apply_color(
        &mut theme.tabline.fg,
        file.tabline_fg.as_deref(),
        "tabline_fg",
    )?;
    apply_color(
        &mut theme.tabline.bg,
        file.tabline_bg.as_deref(),
        "tabline_bg",
    )?;
    apply_color(
        &mut theme.tabline.active_fg,
        file.tabline_active_fg.as_deref(),
        "tabline_active_fg",
    )?;
    apply_color(
        &mut theme.tabline.active_bg,
        file.tabline_active_bg.as_deref(),
        "tabline_active_bg",
    )?;
    apply_color(
        &mut theme.tabline.fill_bg,
        file.tabline_fill_bg.as_deref(),
        "tabline_fill_bg",
    )?;
    apply_color(
        &mut theme.tabline.hidden_fg,
        file.tabline_hidden_fg.as_deref(),
        "tabline_hidden_fg",
    )?;
    apply_color(
        &mut theme.tabline.hover_bg,
        file.tabline_hover_bg.as_deref(),
        "tabline_hover_bg",
    )?;
    apply_color(
        &mut theme.tabline.close_fg,
        file.tabline_close_fg.as_deref(),
        "tabline_close_fg",
    )?;
    if let Some(value) = file.tabline_hover_fg.as_deref() {
        let mut color = theme.tabline.active_fg;
        apply_color(&mut color, Some(value), "tabline_hover_fg")?;
        theme.tabline.hover_fg = Some(color);
    }
    if let Some(value) = file.tabline_preview_fg.as_deref() {
        let mut color = theme.tabline.active_fg;
        apply_color(&mut color, Some(value), "tabline_preview_fg")?;
        theme.tabline.preview_fg = Some(color);
    }
    Ok(())
}
