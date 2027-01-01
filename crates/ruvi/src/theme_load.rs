//! Loading a theme by name, with the line to show for incomplete plugin
//! colors (decision 0033).

use std::fs;
use std::path::Path;

use ruvi_tui::ui::UiTheme;

use super::{
    BUILT_IN_THEMES, DEFAULT_THEME, ThemeError, builtin_default, builtin_theme,
    load_theme_recursive, theme_plugin, validate_theme_name,
};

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
                let reason = first_line(&err);
                format!("theme `{name}`: {reason} (using {DEFAULT_THEME})")
            };
            (
                for_this_terminal(builtin_default(transparent_background)),
                Some(warning),
            )
        }
    }
}

/// A theme that can be chosen.
#[derive(Debug, PartialEq, Eq)]
pub struct ThemeName {
    /// What `theme` in `config.toml` calls it.
    pub name: String,
    /// Whether it is a file of the user's themes folder.
    pub own: bool,
}

/// Every theme there is: the built-in ones, then the files of `themes_dir` by
/// name. A file with the name of a built-in theme takes its place.
#[must_use]
pub fn theme_names(themes_dir: Option<&Path>) -> Vec<ThemeName> {
    let entries = themes_dir.and_then(|dir| fs::read_dir(dir).ok());
    let mut own: Vec<String> = entries
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let is_theme = path.extension().is_some_and(|ext| ext == "toml") && path.is_file();
            let name = path.file_stem()?.to_str()?.to_owned();
            (is_theme && validate_theme_name(&name).is_ok()).then_some(name)
        })
        .collect();
    own.sort();
    let mut names: Vec<ThemeName> = BUILT_IN_THEMES
        .iter()
        .map(|&name| ThemeName {
            name: name.to_owned(),
            own: own.iter().any(|own| own == name),
        })
        .collect();
    own.retain(|name| !BUILT_IN_THEMES.contains(&name.as_str()));
    names.extend(own.into_iter().map(|name| ThemeName { name, own: true }));
    names
}

/// Loads `name` as this terminal shows it, with the line naming incomplete
/// plugin colors, or says in one line why it can't.
pub fn load_for_terminal(
    name: &str,
    themes_dir: Option<&Path>,
    transparent_background: Option<bool>,
) -> Result<(UiTheme, Option<String>), String> {
    let loaded = match themes_dir {
        Some(dir) => load_theme_reporting(name, dir, transparent_background),
        None => builtin_theme(name, transparent_background)
            .map(|theme| (theme, None))
            .ok_or_else(|| ThemeError::NotFound(name.to_owned())),
    };
    match loaded {
        Ok((theme, warning)) => Ok((for_this_terminal(theme), warning)),
        Err(err) => Err(first_line(&err)),
    }
}

/// Loads `name` for interactive switching (`:colorscheme`, theme picker).
///
/// Unlike [`load_theme_or_default`], failures return a single-line error message
/// instead of silently falling back to [`DEFAULT_THEME`]. Every loaded theme is
/// passed through [`for_this_terminal`] so `NO_COLOR` stays intact.
pub fn load_theme_checked(
    name: &str,
    themes_dir: Option<&Path>,
    transparent_background: Option<bool>,
) -> Result<(UiTheme, Option<String>), String> {
    let loaded = match themes_dir {
        Some(dir) => load_theme_reporting(name, dir, transparent_background),
        None => validate_theme_name(name).and_then(|()| {
            builtin_theme(name, transparent_background)
                .map(|theme| (theme, None))
                .ok_or_else(|| ThemeError::NotFound(name.to_owned()))
        }),
    };
    match loaded {
        Ok((theme, warning)) => Ok((for_this_terminal(theme), warning)),
        Err(ThemeError::NotFound(_)) => Err(format!("theme `{name}` not found")),
        Err(err) => Err(format!("theme `{name}`: {}", first_line(&err))),
    }
}

/// The first line of what went wrong: TOML errors draw the place in others.
fn first_line(err: &ThemeError) -> String {
    err.to_string()
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}
/// `theme` as this terminal shows it.
pub(super) fn for_this_terminal(mut theme: UiTheme) -> UiTheme {
    theme.no_color = ruvi_tui::tui::no_color_enabled();
    theme
}

#[cfg(test)]
mod tests {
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

    /// Why: a name here that no longer loads would be a row that does nothing.
    #[test]
    fn every_built_in_theme_is_listed_and_loads() {
        for theme in theme_names(None) {
            assert!(!theme.own);
            assert!(load_for_terminal(&theme.name, None, None).is_ok());
        }
    }

    #[test]
    fn files_come_after_the_built_in_themes_and_one_of_the_same_name_replaces_it() {
        let dir = tempdir().unwrap();
        for file in ["zen.toml", "ash.toml", "ruvi-dark.toml", "notes.md"] {
            fs::write(dir.path().join(file), "").unwrap();
        }
        fs::create_dir(dir.path().join("folder.toml")).unwrap();
        let names = theme_names(Some(dir.path()));
        let shown: Vec<_> = names.iter().map(|t| (t.name.as_str(), t.own)).collect();
        assert_eq!(
            shown,
            [
                ("ruvi-dark", true),
                ("ruvi-light", false),
                ("catppuccin-mocha", false),
                ("high-contrast", false),
                ("ash", true),
                ("zen", true),
            ]
        );
    }

    #[test]
    fn builtin_theme_loads_without_warning() {
        let dir = tempdir().unwrap();
        let (theme, warning) = load_theme_or_default(DEFAULT_THEME, dir.path(), None);
        assert_eq!(theme, builtin_default(None));
        assert_eq!(warning, None);
    }
}
