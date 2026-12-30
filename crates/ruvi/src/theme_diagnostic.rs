//! The diagnostic keys of a theme file.

use ruvi_tui::ui::UiTheme;

use super::{ThemeError, ThemeFile, apply_color, parse_color};

/// Applies the `diagnostic_*` colors `file` sets to `theme`.
pub(super) fn apply_diagnostics(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    let colors = [
        (
            &mut theme.diagnostic_error_fg,
            &file.diagnostic_error_fg,
            "diagnostic_error_fg",
        ),
        (
            &mut theme.diagnostic_warn_fg,
            &file.diagnostic_warn_fg,
            "diagnostic_warn_fg",
        ),
        (
            &mut theme.diagnostic_info_fg,
            &file.diagnostic_info_fg,
            "diagnostic_info_fg",
        ),
        (
            &mut theme.diagnostic_hint_fg,
            &file.diagnostic_hint_fg,
            "diagnostic_hint_fg",
        ),
        (
            &mut theme.diagnostic_error_bg,
            &file.diagnostic_error_bg,
            "diagnostic_error_bg",
        ),
        (
            &mut theme.diagnostic_warn_bg,
            &file.diagnostic_warn_bg,
            "diagnostic_warn_bg",
        ),
        (
            &mut theme.diagnostic_info_bg,
            &file.diagnostic_info_bg,
            "diagnostic_info_bg",
        ),
        (
            &mut theme.diagnostic_hint_bg,
            &file.diagnostic_hint_bg,
            "diagnostic_hint_bg",
        ),
    ];
    for (target, raw, field) in colors {
        apply_color(target, raw.as_deref(), field)?;
    }
    apply_blocks(theme, file)
}

/// Applies `diagnostic_blocks` and the `diagnostic_*_block_bg` colors. A key the file leaves out
/// follows the severity's color when the file sets that one, and not the
/// block of the parent theme.
fn apply_blocks(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    let blocks = &mut theme.diagnostic_blocks;
    if let Some(shown) = file.diagnostic_blocks {
        blocks.shown = shown;
    }
    let keys = [
        (
            &mut blocks.error,
            &file.diagnostic_error_block_bg,
            &file.diagnostic_error_fg,
            "diagnostic_error_block_bg",
        ),
        (
            &mut blocks.warn,
            &file.diagnostic_warn_block_bg,
            &file.diagnostic_warn_fg,
            "diagnostic_warn_block_bg",
        ),
        (
            &mut blocks.info,
            &file.diagnostic_info_block_bg,
            &file.diagnostic_info_fg,
            "diagnostic_info_block_bg",
        ),
        (
            &mut blocks.hint,
            &file.diagnostic_hint_block_bg,
            &file.diagnostic_hint_fg,
            "diagnostic_hint_block_bg",
        ),
    ];
    for (target, raw, own_color, field) in keys {
        if let Some(raw) = raw {
            *target = Some(parse_color(raw, field)?);
        } else if own_color.is_some() {
            *target = None;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvi_tui::ui::Color;

    const WINE: Color = Color::Rgb(0xB4, 0x3C, 0x45);

    fn apply(theme: &mut UiTheme, text: &str) {
        apply_diagnostics(theme, &toml::from_str(text).unwrap()).unwrap();
    }

    #[test]
    fn a_block_is_set_apart_from_the_color_of_the_text() {
        let mut theme = UiTheme::default();
        let text_color = theme.diagnostic_error_fg;
        apply(&mut theme, r##"diagnostic_error_block_bg = "#B43C45""##);
        assert_eq!(theme.diagnostic_blocks.error, Some(WINE));
        assert_eq!(theme.diagnostic_blocks.warn, None);
        assert_eq!(theme.diagnostic_error_fg, text_color);
    }

    #[test]
    fn a_theme_turns_blocks_on_and_its_children_keep_them() {
        let mut theme = UiTheme::default();
        assert!(!theme.diagnostic_blocks.shown);
        apply(&mut theme, "diagnostic_blocks = true");
        assert!(theme.diagnostic_blocks.shown);
        apply(&mut theme, r##"diagnostic_error_fg = "#FF0000""##);
        assert!(theme.diagnostic_blocks.shown);
        apply(&mut theme, "diagnostic_blocks = false");
        assert!(!theme.diagnostic_blocks.shown);
    }

    #[test]
    fn a_new_color_does_not_keep_the_block_of_the_parent_theme() {
        let mut theme = UiTheme::default();
        theme.diagnostic_blocks.error = Some(WINE);
        theme.diagnostic_blocks.warn = Some(WINE);
        apply(&mut theme, r##"diagnostic_error_fg = "#FF0000""##);
        assert_eq!(theme.diagnostic_blocks.error, None);
        assert_eq!(theme.diagnostic_blocks.warn, Some(WINE));
    }
}
