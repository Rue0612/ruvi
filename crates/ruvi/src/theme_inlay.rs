//! The inlay hint keys of a theme file.

use ruvi_tui::ui::UiTheme;

use super::{ThemeError, ThemeFile, apply_color};

/// Applies the `inlay_hint_*` colors `file` sets to `theme`.
pub(super) fn apply_inlay(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    apply_color(
        &mut theme.inlay_hint_fg,
        file.inlay_hint_fg.as_deref(),
        "inlay_hint_fg",
    )?;
    apply_color(
        &mut theme.inlay_hint_bg,
        file.inlay_hint_bg.as_deref(),
        "inlay_hint_bg",
    )
}
