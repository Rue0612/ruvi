//! The search and cursor keys of a theme file.

use ruvi_tui::ui::UiTheme;

use super::theme_color::apply_color_or;
use super::{ThemeError, ThemeFile, apply_color};

/// The value of a text color that keeps the hue of the code (decision 0126).
const FROM_SYNTAX: &str = "syntax";
/// The value of `cursor_bg` that leaves the cursor to the terminal.
const TERMINALS_OWN: &str = "none";

/// Applies `cursor_bg` and the `search_*` and `cursearch_*` colors `file` sets
/// to `theme`.
pub(super) fn apply_search(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    let own = (TERMINALS_OWN, "cursor_bg");
    apply_color_or(&mut theme.cursor_bg, file.cursor_bg.as_deref(), own)?;
    let text = (FROM_SYNTAX, "search_fg");
    apply_color_or(&mut theme.search_fg, file.search_fg.as_deref(), text)?;
    apply_color(&mut theme.search_bg, file.search_bg.as_deref(), "search_bg")?;
    let text = (FROM_SYNTAX, "cursearch_fg");
    apply_color_or(&mut theme.cursearch_fg, file.cursearch_fg.as_deref(), text)?;
    apply_color(
        &mut theme.cursearch_bg,
        file.cursearch_bg.as_deref(),
        "cursearch_bg",
    )
}

#[cfg(test)]
mod tests {
    use ruvi_tui::ui::Color;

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

    #[test]
    fn a_theme_colors_the_cursor_and_its_children_may_not() {
        let mut theme = UiTheme::default();
        assert_eq!(theme.cursor_bg, None);
        apply(&mut theme, r##"cursor_bg = "#FFFFFF""##).unwrap();
        assert_eq!(theme.cursor_bg, Some(Color::Rgb(255, 255, 255)));
        apply(&mut theme, "").unwrap();
        assert!(theme.cursor_bg.is_some());
        apply(&mut theme, r#"cursor_bg = "none""#).unwrap();
        assert_eq!(theme.cursor_bg, None);
    }
}
