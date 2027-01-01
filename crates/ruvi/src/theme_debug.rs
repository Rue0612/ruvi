//! The debugger keys of a theme file.

use ruvi_tui::ui::UiTheme;

use super::{ThemeError, ThemeFile, apply_color};

/// Applies the `debug_*` colors `file` sets to `theme`.
pub(super) fn apply_debug(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    apply_color(
        &mut theme.debug.breakpoint,
        file.debug_breakpoint_fg.as_deref(),
        "debug_breakpoint_fg",
    )?;
    apply_color(
        &mut theme.debug.condition,
        file.debug_condition_fg.as_deref(),
        "debug_condition_fg",
    )?;
    apply_color(
        &mut theme.debug.log,
        file.debug_log_fg.as_deref(),
        "debug_log_fg",
    )?;
    apply_color(
        &mut theme.debug.stopped_fg,
        file.debug_stopped_fg.as_deref(),
        "debug_stopped_fg",
    )?;
    apply_color(
        &mut theme.debug.stopped_bg,
        file.debug_stopped_bg.as_deref(),
        "debug_stopped_bg",
    )?;
    apply_color(
        &mut theme.debug.value,
        file.debug_value_fg.as_deref(),
        "debug_value_fg",
    )?;
    apply_color(
        &mut theme.debug.changed,
        file.debug_changed_fg.as_deref(),
        "debug_changed_fg",
    )?;
    apply_color(
        &mut theme.debug.faint,
        file.debug_faint_fg.as_deref(),
        "debug_faint_fg",
    )
}

#[cfg(test)]
mod tests {
    use ruvi_tui::ui::Color;

    use super::*;

    #[test]
    fn omitted_debug_faint_fg_keeps_builtin_default() {
        let mut theme = UiTheme::default();
        let builtin = theme.debug.faint;
        let file = ThemeFile::default();
        apply_debug(&mut theme, &file).unwrap();
        assert_eq!(theme.debug.faint, builtin);
    }

    #[test]
    fn explicit_debug_faint_fg_overrides_builtin_default() {
        let mut theme = UiTheme::default();
        let file = ThemeFile {
            debug_faint_fg: Some("#D0D8E8".to_owned()),
            ..ThemeFile::default()
        };
        apply_debug(&mut theme, &file).unwrap();
        assert_eq!(theme.debug.faint, Color::Rgb(0xD0, 0xD8, 0xE8));
    }
}
