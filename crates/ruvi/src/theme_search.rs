//! The search keys of a theme file.

use ruvi_tui::ui::{Color, UiTheme};

use super::{ThemeError, ThemeFile, apply_color, parse_color};

/// The value of a text color that keeps the hue of the code (decision 0126).
const FROM_SYNTAX: &str = "syntax";

/// Applies the `search_*` and `cursearch_*` colors `file` sets to `theme`.
pub(super) fn apply_search(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    apply_text(&mut theme.search_fg, file.search_fg.as_deref(), "search_fg")?;
    apply_color(&mut theme.search_bg, file.search_bg.as_deref(), "search_bg")?;
    apply_text(
        &mut theme.cursearch_fg,
        file.cursearch_fg.as_deref(),
        "cursearch_fg",
    )?;
    apply_color(
        &mut theme.cursearch_bg,
        file.cursearch_bg.as_deref(),
        "cursearch_bg",
    )
}

fn apply_text(
    target: &mut Option<Color>,
    raw: Option<&str>,
    field: &'static str,
) -> Result<(), ThemeError> {
    if let Some(raw) = raw {
        *target = if raw.trim().eq_ignore_ascii_case(FROM_SYNTAX) {
            None
        } else {
            Some(parse_color(raw, field)?)
        };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(theme: &mut UiTheme, text: &str) -> Result<(), ThemeError> {
        apply_search(theme, &toml::from_str(text).unwrap())
    }

    #[test]
    fn the_text_of_a_match_is_a_color_or_that_of_the_code() {
        let mut theme = UiTheme::default();
        let before = theme.clone();
        apply(&mut theme, r##"search_bg = "#102030""##).unwrap();
        assert_eq!(theme.search_fg, before.search_fg, "left out, it stays");
        apply(&mut theme, r#"search_fg = "syntax""#).unwrap();
        assert_eq!(theme.search_fg, None);
        assert_eq!(theme.cursearch_fg, before.cursearch_fg);
        apply(&mut theme, r#"cursearch_fg = "syntax""#).unwrap();
        assert_eq!(theme.cursearch_fg, None);
        apply(&mut theme, r##"search_fg = "#102030""##).unwrap();
        assert_eq!(theme.search_fg, Some(Color::Rgb(16, 32, 48)));
        let wrong = apply(&mut theme, r#"search_fg = "code""#);
        assert!(matches!(wrong, Err(ThemeError::InvalidColor { .. })));
    }
}
