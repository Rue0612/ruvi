//! Loading a theme by name, with the line to show for incomplete plugin
//! colors (decision 0033).

use std::path::Path;

use ruvi_tui::ui::UiTheme;

use super::{DEFAULT_THEME, ThemeError, builtin_default, load_theme_recursive, theme_plugin};

/// Loads `name` from `themes_dir` (or a built-in theme), resolving `inherits` chains
/// with cycle detection.
pub fn load_theme(
    name: &str,
    themes_dir: &Path,
    transparent_background: Option<bool>,
) -> Result<UiTheme, ThemeError> {
    load_theme_reporting(name, themes_dir, transparent_background).map(|(theme, _)| theme)
}

/// [`load_theme`], with the line naming incomplete plugin colors (decision 0033).
pub fn load_theme_reporting(
    name: &str,
    themes_dir: &Path,
    transparent_background: Option<bool>,
) -> Result<(UiTheme, Option<String>), ThemeError> {
    let mut theme =
        load_theme_recursive(name, themes_dir, transparent_background, &mut Vec::new())?;
    let warning = theme_plugin::drop_incomplete(&mut theme, name);
    Ok((theme, warning))
}

/// Loads `name` from `themes_dir` with the line to show for it, logging a warning and falling
/// back to [`DEFAULT_THEME`] on error.
#[must_use]
pub fn load_theme_or_default(
    name: &str,
    themes_dir: &Path,
    transparent_background: Option<bool>,
) -> (UiTheme, Option<String>) {
    match load_theme_reporting(name, themes_dir, transparent_background) {
        Ok((theme, warning)) => (for_this_terminal(theme), warning),
        Err(err) => {
            log::warn!("failed to load theme `{name}` (falling back to {DEFAULT_THEME}): {err}");
            let warning = if let ThemeError::NotFound(_) = &err {
                format!("theme `{name}` not found (using {DEFAULT_THEME})")
            } else {
                let detail = err.to_string();
                let reason = detail.lines().next().unwrap_or_default();
                format!("theme `{name}`: {reason} (using {DEFAULT_THEME})")
            };
            (
                for_this_terminal(builtin_default(transparent_background)),
                Some(warning),
            )
        }
    }
}

/// `theme` as this terminal shows it.
pub(super) fn for_this_terminal(mut theme: UiTheme) -> UiTheme {
    theme.no_color = ruvi_tui::tui::no_color_enabled();
    theme
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn nonexistent_theme_falls_back_with_warning() {
        let dir = tempdir().unwrap();
        let (theme, warning) = load_theme_or_default("nonexistent", dir.path(), None);
        assert_eq!(theme, builtin_default(None));
        let warning = warning.expect("missing theme must return a warning");
        assert!(warning.contains("nonexistent"), "{warning}");
        assert!(warning.contains(DEFAULT_THEME), "{warning}");
        assert!(!warning.contains('\n'), "must be one line: {warning}");
    }

    #[test]
    fn malformed_theme_falls_back_with_single_line_warning() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("broken.toml"), "fg = [unclosed\n").unwrap();
        let (theme, warning) = load_theme_or_default("broken", dir.path(), Some(false));
        assert_eq!(theme, builtin_default(Some(false)));
        let warning = warning.expect("malformed theme must return a warning");
        assert!(warning.contains("broken"), "{warning}");
        assert!(warning.contains(DEFAULT_THEME), "{warning}");
        assert!(!warning.contains('\n'), "must be one line: {warning}");
    }

    #[test]
    fn builtin_theme_loads_without_warning() {
        let dir = tempdir().unwrap();
        let (theme, warning) = load_theme_or_default(DEFAULT_THEME, dir.path(), None);
        assert_eq!(theme, builtin_default(None));
        assert_eq!(warning, None);
    }
}
