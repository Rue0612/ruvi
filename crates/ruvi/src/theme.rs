//! Theme loading, `catppuccin-mocha` built-in palette, and `inherits` chain resolution.
//!
//! Custom themes live under `~/.config/ruvi/themes/<name>.toml` and may inherit
//! from another theme via `inherits = "<parent>"`. Cycles in the inheritance
//! graph are detected and reported gracefully without unbounded recursion.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use ruvi_core::highlight::HighlightGroup;
use ruvi_tui::ui::{CellModifiers, Color, FileIconKind, SyntaxStyle, UiTheme};
use thiserror::Error;

#[path = "theme_file.rs"]
mod theme_file;
pub use self::theme_file::ThemeFile;

const MAX_INHERIT_DEPTH: usize = 32;
const CATPPUCCIN_MOCHA_BASE: Color = Color::Rgb(0x1E, 0x1E, 0x2E);
const CATPPUCCIN_MOCHA_MANTLE: Color = Color::Rgb(0x18, 0x18, 0x25);
/// Catppuccin Mocha Surface1 (`#45475A`), the `Folded` background when not transparent.
const CATPPUCCIN_MOCHA_SURFACE1: Color = Color::Rgb(0x45, 0x47, 0x5A);

/// Errors produced while loading or resolving a theme file.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ThemeError {
    /// Theme name is empty or contains path traversal characters.
    #[error("invalid theme name: {0:?}")]
    InvalidName(String),
    /// Theme file does not exist and is not a built-in theme.
    #[error("theme not found: {0:?}")]
    NotFound(String),
    /// Inheritance cycle detected while resolving `inherits`.
    #[error("theme inheritance cycle detected: {}", .0.join(" -> "))]
    CycleDetected(Vec<String>),
    /// Inheritance chain exceeded [`MAX_INHERIT_DEPTH`].
    #[error("theme inheritance depth exceeded limit ({MAX_INHERIT_DEPTH})")]
    DepthExceeded,
    /// Invalid color specification in TOML.
    #[error("invalid color value for `{field}`: {value:?}")]
    InvalidColor {
        /// Theme field name.
        field: &'static str,
        /// Offending raw value.
        value: String,
    },
    /// Unknown key in the `[syntax]` table.
    #[error("unknown syntax highlight group `{0}`")]
    UnknownSyntaxGroup(String),
    /// Unknown key in the `[file_icons]` table.
    #[error("unknown file icon kind `{0}`")]
    UnknownFileIconKind(String),
    /// Filesystem read error.
    #[error("failed to read theme {name:?}: {reason}")]
    Io {
        /// Theme name.
        name: String,
        /// Error description.
        reason: String,
    },
    /// TOML parse error.
    #[error("failed to parse theme {name:?}: {reason}")]
    Parse {
        /// Theme name.
        name: String,
        /// Error description.
        reason: String,
    },
}

/// Returns the built-in `catppuccin-mocha` [`UiTheme`].
///
/// When `transparent_background` is `true`, `bg`, `cmdline_bg`, and `tabline_bg` are
/// [`Color::Reset`]; when `false`, all three use Mocha Base (`#1E1E2E`).
#[must_use]
pub const fn builtin_catppuccin_mocha(transparent_background: bool) -> UiTheme {
    let mut theme = UiTheme::catppuccin_mocha_transparent();
    if !transparent_background {
        theme.bg = CATPPUCCIN_MOCHA_BASE;
        theme.cmdline_bg = CATPPUCCIN_MOCHA_BASE;
        theme.tabline_active_bg = CATPPUCCIN_MOCHA_BASE;
        theme.tabline_fill_bg = CATPPUCCIN_MOCHA_MANTLE;
        theme.folded_bg = CATPPUCCIN_MOCHA_SURFACE1;
    }
    theme
}

/// Loads `name` from `themes_dir` (or built-in `catppuccin-mocha`), resolving `inherits` chains
/// with cycle detection.
pub fn load_theme(
    name: &str,
    themes_dir: &Path,
    transparent_background: bool,
) -> Result<UiTheme, ThemeError> {
    let mut visited = Vec::new();
    load_theme_recursive(name, themes_dir, transparent_background, &mut visited)
}

/// Loads `name` from `themes_dir`, logging a warning and falling back to built-in
/// `catppuccin-mocha` on error.
#[must_use]
pub fn load_theme_or_default(
    name: &str,
    themes_dir: &Path,
    transparent_background: bool,
) -> UiTheme {
    match load_theme(name, themes_dir, transparent_background) {
        Ok(theme) => theme,
        Err(err) => {
            tracing::warn!(theme = %name, "failed to load theme (falling back to catppuccin-mocha): {err}");
            builtin_catppuccin_mocha(transparent_background)
        }
    }
}

fn load_theme_recursive(
    name: &str,
    themes_dir: &Path,
    transparent_background: bool,
    visited: &mut Vec<String>,
) -> Result<UiTheme, ThemeError> {
    validate_theme_name(name)?;

    if visited.iter().any(|seen| seen == name) {
        let mut cycle = visited.clone();
        cycle.push(name.to_owned());
        return Err(ThemeError::CycleDetected(cycle));
    }
    if visited.len() >= MAX_INHERIT_DEPTH {
        return Err(ThemeError::DepthExceeded);
    }

    visited.push(name.to_owned());

    let path = themes_dir.join(format!("{name}.toml"));
    let parsed = match fs::read_to_string(&path) {
        Ok(raw) => toml::from_str::<ThemeFile>(&raw).map_err(|err| ThemeError::Parse {
            name: name.to_owned(),
            reason: err.to_string(),
        })?,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            visited.pop();
            if name == "catppuccin-mocha" {
                return Ok(builtin_catppuccin_mocha(transparent_background));
            }
            return Err(ThemeError::NotFound(name.to_owned()));
        }
        Err(err) => {
            visited.pop();
            return Err(ThemeError::Io {
                name: name.to_owned(),
                reason: err.to_string(),
            });
        }
    };

    let effective_transparent = parsed
        .transparent_background
        .unwrap_or(transparent_background);

    let mut theme = if let Some(parent) = parsed.inherits.as_deref() {
        load_theme_recursive(parent, themes_dir, effective_transparent, visited)?
    } else {
        builtin_catppuccin_mocha(effective_transparent)
    };

    visited.pop();

    if let Some(t) = parsed.transparent_background {
        if t {
            theme.bg = Color::Reset;
            theme.cmdline_bg = Color::Reset;
            theme.tabline_bg = Color::Reset;
        } else {
            if theme.bg == Color::Reset {
                theme.bg = CATPPUCCIN_MOCHA_BASE;
            }
            if theme.cmdline_bg == Color::Reset {
                theme.cmdline_bg = CATPPUCCIN_MOCHA_BASE;
            }
            if theme.tabline_bg == Color::Reset {
                theme.tabline_bg = CATPPUCCIN_MOCHA_BASE;
            }
        }
    }

    apply_theme_file(&mut theme, &parsed)?;
    Ok(theme)
}

fn validate_theme_name(name: &str) -> Result<(), ThemeError> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        return Err(ThemeError::InvalidName(name.to_owned()));
    }
    Ok(())
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn apply_theme_file(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    apply_color(&mut theme.fg, file.fg.as_deref(), "fg")?;
    apply_color(&mut theme.bg, file.bg.as_deref(), "bg")?;
    apply_color(
        &mut theme.cursorline_bg,
        file.cursorline_bg.as_deref(),
        "cursorline_bg",
    )?;
    apply_color(&mut theme.gutter_fg, file.gutter_fg.as_deref(), "gutter_fg")?;
    apply_color(
        &mut theme.gutter_active_fg,
        file.gutter_active_fg.as_deref(),
        "gutter_active_fg",
    )?;
    apply_color(&mut theme.sign_fg, file.sign_fg.as_deref(), "sign_fg")?;
    apply_color(
        &mut theme.statusline_fg,
        file.statusline_fg.as_deref(),
        "statusline_fg",
    )?;
    apply_color(
        &mut theme.statusline_bg,
        file.statusline_bg.as_deref(),
        "statusline_bg",
    )?;
    apply_color(
        &mut theme.statusline_mode_fg,
        file.statusline_mode_fg.as_deref(),
        "statusline_mode_fg",
    )?;
    apply_color(
        &mut theme.statusline_mode_bg,
        file.statusline_mode_bg.as_deref(),
        "statusline_mode_bg",
    )?;
    apply_color(
        &mut theme.cmdline_fg,
        file.cmdline_fg.as_deref(),
        "cmdline_fg",
    )?;
    apply_color(
        &mut theme.cmdline_bg,
        file.cmdline_bg.as_deref(),
        "cmdline_bg",
    )?;
    apply_color(
        &mut theme.float_border_fg,
        file.float_border_fg.as_deref(),
        "float_border_fg",
    )?;
    apply_color(
        &mut theme.float_title_fg,
        file.float_title_fg.as_deref(),
        "float_title_fg",
    )?;
    apply_color(&mut theme.float_fg, file.float_fg.as_deref(), "float_fg")?;
    apply_color(&mut theme.float_bg, file.float_bg.as_deref(), "float_bg")?;
    apply_color(
        &mut theme.whitespace_fg,
        file.whitespace_fg.as_deref(),
        "whitespace_fg",
    )?;
    apply_color(&mut theme.tilde_fg, file.tilde_fg.as_deref(), "tilde_fg")?;
    apply_color(
        &mut theme.foldcolumn_fg,
        file.foldcolumn_fg.as_deref(),
        "foldcolumn_fg",
    )?;
    apply_color(&mut theme.folded_fg, file.folded_fg.as_deref(), "folded_fg")?;
    apply_color(&mut theme.folded_bg, file.folded_bg.as_deref(), "folded_bg")?;
    apply_color(
        &mut theme.which_key_group_fg,
        file.which_key_group_fg.as_deref(),
        "which_key_group_fg",
    )?;
    apply_color(
        &mut theme.which_key_desc_fg,
        file.which_key_desc_fg.as_deref(),
        "which_key_desc_fg",
    )?;
    apply_color(
        &mut theme.which_key_separator_fg,
        file.which_key_separator_fg.as_deref(),
        "which_key_separator_fg",
    )?;
    apply_color(
        &mut theme.progress_title_fg,
        file.progress_title_fg.as_deref(),
        "progress_title_fg",
    )?;
    apply_color(
        &mut theme.progress_icon_fg,
        file.progress_icon_fg.as_deref(),
        "progress_icon_fg",
    )?;
    apply_color(
        &mut theme.progress_running_fg,
        file.progress_running_fg.as_deref(),
        "progress_running_fg",
    )?;
    apply_color(
        &mut theme.progress_done_fg,
        file.progress_done_fg.as_deref(),
        "progress_done_fg",
    )?;
    apply_color(
        &mut theme.dialog_key_fg,
        file.dialog_key_fg.as_deref(),
        "dialog_key_fg",
    )?;
    apply_color(
        &mut theme.dialog_selected_bg,
        file.dialog_selected_bg.as_deref(),
        "dialog_selected_bg",
    )?;
    apply_color(
        &mut theme.mark_sign_fg,
        file.mark_sign_fg.as_deref(),
        "mark_sign_fg",
    )?;
    apply_color(
        &mut theme.diagnostic_error_fg,
        file.diagnostic_error_fg.as_deref(),
        "diagnostic_error_fg",
    )?;
    apply_color(
        &mut theme.diagnostic_warn_fg,
        file.diagnostic_warn_fg.as_deref(),
        "diagnostic_warn_fg",
    )?;
    apply_color(
        &mut theme.diagnostic_info_fg,
        file.diagnostic_info_fg.as_deref(),
        "diagnostic_info_fg",
    )?;
    apply_color(
        &mut theme.diagnostic_hint_fg,
        file.diagnostic_hint_fg.as_deref(),
        "diagnostic_hint_fg",
    )?;
    apply_color(
        &mut theme.diagnostic_error_bg,
        file.diagnostic_error_bg.as_deref(),
        "diagnostic_error_bg",
    )?;
    apply_color(
        &mut theme.diagnostic_warn_bg,
        file.diagnostic_warn_bg.as_deref(),
        "diagnostic_warn_bg",
    )?;
    apply_color(
        &mut theme.diagnostic_info_bg,
        file.diagnostic_info_bg.as_deref(),
        "diagnostic_info_bg",
    )?;
    apply_color(
        &mut theme.diagnostic_hint_bg,
        file.diagnostic_hint_bg.as_deref(),
        "diagnostic_hint_bg",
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
        &mut theme.statusline_insert_bg,
        file.statusline_insert_bg.as_deref(),
        "statusline_insert_bg",
    )?;
    apply_color(
        &mut theme.statusline_visual_bg,
        file.statusline_visual_bg.as_deref(),
        "statusline_visual_bg",
    )?;
    apply_color(
        &mut theme.statusline_replace_bg,
        file.statusline_replace_bg.as_deref(),
        "statusline_replace_bg",
    )?;
    apply_color(
        &mut theme.statusline_command_bg,
        file.statusline_command_bg.as_deref(),
        "statusline_command_bg",
    )?;
    apply_color(
        &mut theme.statusline_other_bg,
        file.statusline_other_bg.as_deref(),
        "statusline_other_bg",
    )?;
    apply_color(
        &mut theme.statusline_devinfo_fg,
        file.statusline_devinfo_fg.as_deref(),
        "statusline_devinfo_fg",
    )?;
    apply_color(
        &mut theme.statusline_devinfo_bg,
        file.statusline_devinfo_bg.as_deref(),
        "statusline_devinfo_bg",
    )?;
    apply_color(
        &mut theme.undercurl_warn,
        file.undercurl_warn.as_deref(),
        "undercurl_warn",
    )?;
    apply_color(
        &mut theme.undercurl_error,
        file.undercurl_error.as_deref(),
        "undercurl_error",
    )?;
    apply_color(
        &mut theme.undercurl_info,
        file.undercurl_info.as_deref(),
        "undercurl_info",
    )?;
    apply_color(
        &mut theme.undercurl_hint,
        file.undercurl_hint.as_deref(),
        "undercurl_hint",
    )?;
    apply_color(&mut theme.visual_bg, file.visual_bg.as_deref(), "visual_bg")?;
    apply_color(
        &mut theme.divider_fg,
        file.divider_fg.as_deref(),
        "divider_fg",
    )?;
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
        &mut theme.statusline_inactive_fg,
        file.statusline_inactive_fg.as_deref(),
        "statusline_inactive_fg",
    )?;
    apply_color(
        &mut theme.statusline_inactive_bg,
        file.statusline_inactive_bg.as_deref(),
        "statusline_inactive_bg",
    )?;
    apply_color(
        &mut theme.diff_add_bg,
        file.diff_add_bg.as_deref(),
        "diff_add_bg",
    )?;
    apply_color(
        &mut theme.diff_delete_bg,
        file.diff_delete_bg.as_deref(),
        "diff_delete_bg",
    )?;
    apply_color(
        &mut theme.diff_change_bg,
        file.diff_change_bg.as_deref(),
        "diff_change_bg",
    )?;
    apply_color(
        &mut theme.diff_text_bg,
        file.diff_text_bg.as_deref(),
        "diff_text_bg",
    )?;
    apply_color(&mut theme.search_fg, file.search_fg.as_deref(), "search_fg")?;
    apply_color(&mut theme.search_bg, file.search_bg.as_deref(), "search_bg")?;
    apply_color(
        &mut theme.cursearch_fg,
        file.cursearch_fg.as_deref(),
        "cursearch_fg",
    )?;
    apply_color(
        &mut theme.cursearch_bg,
        file.cursearch_bg.as_deref(),
        "cursearch_bg",
    )?;
    apply_color(&mut theme.yank_fg, file.yank_fg.as_deref(), "yank_fg")?;
    apply_color(&mut theme.yank_bg, file.yank_bg.as_deref(), "yank_bg")?;
    apply_color(
        &mut theme.packages_ok_fg,
        file.packages_ok_fg.as_deref(),
        "packages_ok_fg",
    )?;
    apply_color(
        &mut theme.packages_outdated_fg,
        file.packages_outdated_fg.as_deref(),
        "packages_outdated_fg",
    )?;
    apply_color(
        &mut theme.packages_failed_fg,
        file.packages_failed_fg.as_deref(),
        "packages_failed_fg",
    )?;
    apply_color(
        &mut theme.packages_busy_fg,
        file.packages_busy_fg.as_deref(),
        "packages_busy_fg",
    )?;
    apply_color(
        &mut theme.plugin_accent_fg,
        file.plugin_accent_fg.as_deref(),
        "plugin_accent_fg",
    )?;
    apply_color(
        &mut theme.plugin_key_fg,
        file.plugin_key_fg.as_deref(),
        "plugin_key_fg",
    )?;
    apply_color(
        &mut theme.plugin_muted_fg,
        file.plugin_muted_fg.as_deref(),
        "plugin_muted_fg",
    )?;
    apply_color(
        &mut theme.plugin_ok_fg,
        file.plugin_ok_fg.as_deref(),
        "plugin_ok_fg",
    )?;
    apply_color(
        &mut theme.plugin_warn_fg,
        file.plugin_warn_fg.as_deref(),
        "plugin_warn_fg",
    )?;
    apply_color(
        &mut theme.plugin_error_fg,
        file.plugin_error_fg.as_deref(),
        "plugin_error_fg",
    )?;
    apply_color(
        &mut theme.plugin_info_fg,
        file.plugin_info_fg.as_deref(),
        "plugin_info_fg",
    )?;
    apply_color(
        &mut theme.indent_guide_fg,
        file.indent_guide_fg.as_deref(),
        "indent_guide_fg",
    )?;
    apply_color(
        &mut theme.indent_scope_fg,
        file.indent_scope_fg.as_deref(),
        "indent_scope_fg",
    )?;
    apply_color(
        &mut theme.todo_fix_fg,
        file.todo_fix_fg.as_deref(),
        "todo_fix_fg",
    )?;
    apply_color(
        &mut theme.todo_todo_fg,
        file.todo_todo_fg.as_deref(),
        "todo_todo_fg",
    )?;
    apply_color(
        &mut theme.todo_hack_fg,
        file.todo_hack_fg.as_deref(),
        "todo_hack_fg",
    )?;
    apply_color(
        &mut theme.todo_warn_fg,
        file.todo_warn_fg.as_deref(),
        "todo_warn_fg",
    )?;
    apply_color(
        &mut theme.todo_perf_fg,
        file.todo_perf_fg.as_deref(),
        "todo_perf_fg",
    )?;
    apply_color(
        &mut theme.todo_note_fg,
        file.todo_note_fg.as_deref(),
        "todo_note_fg",
    )?;
    apply_color(
        &mut theme.todo_test_fg,
        file.todo_test_fg.as_deref(),
        "todo_test_fg",
    )?;
    apply_color(
        &mut theme.todo_keyword_fg,
        file.todo_keyword_fg.as_deref(),
        "todo_keyword_fg",
    )?;
    for (name, value) in file.syntax.iter().flatten() {
        let group = HighlightGroup::from_name(name)
            .ok_or_else(|| ThemeError::UnknownSyntaxGroup(name.clone()))?;
        let style = if value.trim().eq_ignore_ascii_case("none") {
            None
        } else {
            let modifiers = theme
                .syntax
                .get(group)
                .map_or(CellModifiers::NONE, |st| st.modifiers);
            Some(SyntaxStyle::with(parse_color(value, "syntax")?, modifiers))
        };
        theme.syntax.set(group, style);
    }
    for (name, value) in file.file_icons.iter().flatten() {
        let kind = FileIconKind::from_name(name)
            .ok_or_else(|| ThemeError::UnknownFileIconKind(name.clone()))?;
        theme
            .file_icons
            .set(kind, parse_color(value, "file_icons")?);
    }
    Ok(())
}

fn apply_color(
    target: &mut Color,
    raw: Option<&str>,
    field: &'static str,
) -> Result<(), ThemeError> {
    if let Some(value) = raw {
        *target = parse_color(value, field)?;
    }
    Ok(())
}

/// Parses a color string (`"#RRGGBB"`, `"reset"`, or `"transparent"`) into [`Color`].
pub fn parse_color(raw: &str, field: &'static str) -> Result<Color, ThemeError> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("reset") || trimmed.eq_ignore_ascii_case("transparent") {
        return Ok(Color::Reset);
    }
    let hex = trimmed
        .strip_prefix('#')
        .ok_or_else(|| ThemeError::InvalidColor {
            field,
            value: raw.to_owned(),
        })?;
    if hex.len() != 6 || !hex.is_ascii() {
        return Err(ThemeError::InvalidColor {
            field,
            value: raw.to_owned(),
        });
    }
    let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| ThemeError::InvalidColor {
        field,
        value: raw.to_owned(),
    })?;
    let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| ThemeError::InvalidColor {
        field,
        value: raw.to_owned(),
    })?;
    let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| ThemeError::InvalidColor {
        field,
        value: raw.to_owned(),
    })?;
    Ok(Color::Rgb(r, g, b))
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;
