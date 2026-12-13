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
use serde::{Deserialize, Serialize};
use thiserror::Error;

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

/// Deserialized TOML representation of `~/.config/ruvi/themes/<name>.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeFile {
    /// Optional parent theme name to inherit from.
    pub inherits: Option<String>,
    /// Optional override for transparent terminal background (`Color::Reset`).
    pub transparent_background: Option<bool>,
    /// Normal text foreground color.
    pub fg: Option<String>,
    /// Normal buffer background color.
    pub bg: Option<String>,
    /// Cursorline background color.
    pub cursorline_bg: Option<String>,
    /// Inactive gutter line-number foreground color.
    pub gutter_fg: Option<String>,
    /// Active gutter line-number foreground color.
    pub gutter_active_fg: Option<String>,
    /// Signcolumn glyph foreground color.
    pub sign_fg: Option<String>,
    /// Statusline foreground color.
    pub statusline_fg: Option<String>,
    /// Statusline background color.
    pub statusline_bg: Option<String>,
    /// Statusline mode badge foreground color.
    pub statusline_mode_fg: Option<String>,
    /// Statusline mode badge background color.
    pub statusline_mode_bg: Option<String>,
    /// Command-line foreground color.
    pub cmdline_fg: Option<String>,
    /// Command-line background color.
    pub cmdline_bg: Option<String>,
    /// Floating window border color.
    pub float_border_fg: Option<String>,
    /// Floating window title color.
    pub float_title_fg: Option<String>,
    /// Floating window interior foreground color.
    pub float_fg: Option<String>,
    /// Floating window interior background color.
    pub float_bg: Option<String>,
    /// Visible `listchars` whitespace glyph color.
    pub whitespace_fg: Option<String>,
    /// Post-EOF `~` filler glyph color.
    pub tilde_fg: Option<String>,
    /// Fold marker color in the fold column.
    pub foldcolumn_fg: Option<String>,
    /// Closed fold line foreground color.
    pub folded_fg: Option<String>,
    /// Closed fold line background color.
    pub folded_bg: Option<String>,
    /// Key hint popup group color.
    pub which_key_group_fg: Option<String>,
    /// Key hint popup description color.
    pub which_key_desc_fg: Option<String>,
    /// Key hint popup separator and value color.
    pub which_key_separator_fg: Option<String>,
    /// Progress window server name color.
    pub progress_title_fg: Option<String>,
    /// Progress window spinner and done mark color.
    pub progress_icon_fg: Option<String>,
    /// Progress window running work title color.
    pub progress_running_fg: Option<String>,
    /// Progress window finished work title color.
    pub progress_done_fg: Option<String>,
    /// Choice dialog shortcut letters and selection marker.
    pub dialog_key_fg: Option<String>,
    /// Choice dialog background of the selected answer.
    pub dialog_selected_bg: Option<String>,
    /// Mark letters in the sign column.
    pub mark_sign_fg: Option<String>,
    /// Error sign, undercurl and virtual text color (`DiagnosticError`).
    pub diagnostic_error_fg: Option<String>,
    /// Warning sign, undercurl and virtual text color (`DiagnosticWarn`).
    pub diagnostic_warn_fg: Option<String>,
    /// Info sign and virtual text color (`DiagnosticInfo`).
    pub diagnostic_info_fg: Option<String>,
    /// Hint sign and virtual text color (`DiagnosticHint`).
    pub diagnostic_hint_fg: Option<String>,
    /// Error virtual text background (`DiagnosticVirtualTextError`).
    pub diagnostic_error_bg: Option<String>,
    /// Warning virtual text background.
    pub diagnostic_warn_bg: Option<String>,
    /// Info virtual text background.
    pub diagnostic_info_bg: Option<String>,
    /// Hint virtual text background.
    pub diagnostic_hint_bg: Option<String>,
    /// Tabline background after the last tab.
    pub tabline_fill_bg: Option<String>,
    /// Tabline window-count color.
    pub tabline_count_fg: Option<String>,
    /// Statusline mode color in Insert mode.
    pub statusline_insert_bg: Option<String>,
    /// Statusline mode color in Visual modes.
    pub statusline_visual_bg: Option<String>,
    /// Statusline mode color in Replace mode.
    pub statusline_replace_bg: Option<String>,
    /// Statusline mode color in Command mode.
    pub statusline_command_bg: Option<String>,
    /// Statusline mode color in other modes (Select, Terminal, ...).
    pub statusline_other_bg: Option<String>,
    /// Statusline git/diagnostics and file info text color.
    pub statusline_devinfo_fg: Option<String>,
    /// Statusline git/diagnostics and file info background color.
    pub statusline_devinfo_bg: Option<String>,
    /// Warning undercurl color.
    pub undercurl_warn: Option<String>,
    /// Error undercurl color.
    pub undercurl_error: Option<String>,
    /// Info undercurl color.
    pub undercurl_info: Option<String>,
    /// Hint undercurl color.
    pub undercurl_hint: Option<String>,
    /// Active Visual selection highlight background color.
    pub visual_bg: Option<String>,
    /// Split pane divider (`│` / `─`) foreground color.
    pub divider_fg: Option<String>,
    /// Inactive tabline text foreground color.
    pub tabline_fg: Option<String>,
    /// Inactive tabline background color.
    pub tabline_bg: Option<String>,
    /// Active tabline tab foreground color.
    pub tabline_active_fg: Option<String>,
    /// Active tabline tab background color.
    pub tabline_active_bg: Option<String>,
    /// Inactive split pane statusline foreground color.
    pub statusline_inactive_fg: Option<String>,
    /// Inactive split pane statusline background color.
    pub statusline_inactive_bg: Option<String>,
    /// Added diff line background color.
    pub diff_add_bg: Option<String>,
    /// Deleted/filler diff line background color.
    pub diff_delete_bg: Option<String>,
    /// Modified diff line background color.
    pub diff_change_bg: Option<String>,
    /// Inline changed byte span background color inside modified diff lines.
    pub diff_text_bg: Option<String>,
    /// Search match foreground color (`Search`).
    pub search_fg: Option<String>,
    /// Search match background color (`Search`).
    pub search_bg: Option<String>,
    /// Current focused search match foreground color (`CurSearch`).
    pub cursearch_fg: Option<String>,
    /// Current focused search match background color (`CurSearch`).
    pub cursearch_bg: Option<String>,
    /// Just-yanked text foreground (`IncSearch`).
    pub yank_fg: Option<String>,
    /// Just-yanked text background (`IncSearch`).
    pub yank_bg: Option<String>,
    /// `:Packages`: an installed, current package.
    pub packages_ok_fg: Option<String>,
    /// `:Packages`: a package with an update available.
    pub packages_outdated_fg: Option<String>,
    /// `:Packages`: a failed job and error messages.
    pub packages_failed_fg: Option<String>,
    /// `:Packages`: the running job.
    pub packages_busy_fg: Option<String>,
    /// Plugin views: highlighted text in plugin views.
    pub plugin_accent_fg: Option<String>,
    /// Plugin views: key names in a plugin view's legend.
    pub plugin_key_fg: Option<String>,
    /// Plugin views: secondary text in plugin views.
    pub plugin_muted_fg: Option<String>,
    /// Plugin views: plugin view text: something went well.
    pub plugin_ok_fg: Option<String>,
    /// Plugin views: plugin view text: needs attention.
    pub plugin_warn_fg: Option<String>,
    /// Plugin views: plugin view text: failed.
    pub plugin_error_fg: Option<String>,
    /// Plugin views: plugin view text: neutral information.
    pub plugin_info_fg: Option<String>,
    /// Indent guide color (`IblIndent`).
    pub indent_guide_fg: Option<String>,
    /// Scope guide and underline color (`IblScope`).
    pub indent_scope_fg: Option<String>,
    /// Todo comment color: `FIX`, `FIXME`, `BUG`, `FIXIT`, `ISSUE` (`TodoFgFIX`).
    pub todo_fix_fg: Option<String>,
    /// Todo comment color: `TODO` (`TodoFgTODO`).
    pub todo_todo_fg: Option<String>,
    /// Todo comment color: `HACK` (`TodoFgHACK`).
    pub todo_hack_fg: Option<String>,
    /// Todo comment color: `WARN`, `WARNING`, `XXX` (`TodoFgWARN`).
    pub todo_warn_fg: Option<String>,
    /// Todo comment color: `PERF`, `OPTIM`, `PERFORMANCE`, `OPTIMIZE` (`TodoFgPERF`).
    pub todo_perf_fg: Option<String>,
    /// Todo comment color: `NOTE`, `INFO` (`TodoFgNOTE`).
    pub todo_note_fg: Option<String>,
    /// Todo comment color: `TEST`, `TESTING`, `PASSED`, `FAILED` (`TodoFgTEST`).
    pub todo_test_fg: Option<String>,
    /// Text color of the todo keyword badge, drawn on the keyword color (`TodoBg*`).
    pub todo_keyword_fg: Option<String>,
    /// Syntax colors by highlight group (`[syntax]` table, e.g. `keyword = "#CBA6F7"`;
    /// `"none"` keeps the normal text color).
    pub syntax: Option<std::collections::BTreeMap<String, String>>,
    /// File explorer icon colors by file kind (`[file_icons]` table, e.g. `rust = "#FAB387"`).
    pub file_icons: Option<std::collections::BTreeMap<String, String>>,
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
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn builtin_catppuccin_mocha_respects_transparent_background() {
        let transparent = builtin_catppuccin_mocha(true);
        assert_eq!(transparent.bg, Color::Reset);
        assert_eq!(transparent.cmdline_bg, Color::Reset);

        let opaque = builtin_catppuccin_mocha(false);
        assert_eq!(opaque.bg, Color::Rgb(0x1E, 0x1E, 0x2E));
        assert_eq!(opaque.cmdline_bg, Color::Rgb(0x1E, 0x1E, 0x2E));
        assert_eq!(opaque.fg, transparent.fg);
    }

    #[test]
    fn resolves_inherits_chain_from_toml() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("base.toml"),
            r##"
inherits = "catppuccin-mocha"
fg = "#ECEFF4"
statusline_mode_bg = "#A3BE8C"
"##,
        )
        .unwrap();
        fs::write(
            dir.path().join("child.toml"),
            r##"
inherits = "base"
cursorline_bg = "#2E3440"
"##,
        )
        .unwrap();

        let theme = load_theme("child", dir.path(), true).unwrap();
        assert_eq!(theme.fg, Color::Rgb(0xEC, 0xEF, 0xF4));
        assert_eq!(theme.statusline_mode_bg, Color::Rgb(0xA3, 0xBE, 0x8C));
        assert_eq!(theme.cursorline_bg, Color::Rgb(0x2E, 0x34, 0x40));
        assert_eq!(theme.bg, Color::Reset);
    }

    #[test]
    fn detects_inheritance_cycles_without_recursing_infinitely() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.toml"), "inherits = \"b\"\n").unwrap();
        fs::write(dir.path().join("b.toml"), "inherits = \"a\"\n").unwrap();

        let err = load_theme("a", dir.path(), true).unwrap_err();
        assert_eq!(
            err,
            ThemeError::CycleDetected(vec!["a".to_owned(), "b".to_owned(), "a".to_owned()])
        );

        // Graceful fallback never panics
        let fallback = load_theme_or_default("a", dir.path(), true);
        assert_eq!(fallback, builtin_catppuccin_mocha(true));
    }

    #[test]
    fn rejects_path_traversal_and_invalid_hex() {
        let dir = tempdir().unwrap();
        assert!(matches!(
            load_theme("../evil", dir.path(), true),
            Err(ThemeError::InvalidName(_))
        ));

        fs::write(dir.path().join("bad.toml"), "fg = \"#GGGGGG\"\n").unwrap();
        assert!(matches!(
            load_theme("bad", dir.path(), true),
            Err(ThemeError::InvalidColor { field: "fg", .. })
        ));
    }

    #[test]
    fn loads_wave2a_extended_fields_and_preserves_m1_compatibility() {
        let dir = tempdir().unwrap();
        // M1-only theme file must still load cleanly with default Wave 2A palette fields.
        fs::write(
            dir.path().join("m1_only.toml"),
            r##"
inherits = "catppuccin-mocha"
fg = "#E0E0E0"
"##,
        )
        .unwrap();
        let m1 = load_theme("m1_only", dir.path(), true).unwrap();
        let defaults = builtin_catppuccin_mocha(true);
        assert_eq!(m1.fg, Color::Rgb(0xE0, 0xE0, 0xE0));
        assert_eq!(m1.visual_bg, defaults.visual_bg);
        assert_eq!(m1.divider_fg, defaults.divider_fg);
        assert_eq!(m1.tabline_bg, defaults.tabline_bg);
        assert_eq!(m1.tabline_fill_bg, Color::Reset);
        assert_eq!(m1.diff_add_bg, defaults.diff_add_bg);

        // Extended Wave 2A fields override and inherit properly.
        fs::write(
            dir.path().join("wave2a.toml"),
            r##"
inherits = "m1_only"
visual_bg = "#112233"
divider_fg = "#223344"
tabline_fg = "#334455"
tabline_bg = "#445566"
tabline_active_fg = "#556677"
tabline_active_bg = "#667788"
statusline_inactive_fg = "#778899"
statusline_inactive_bg = "#8899AA"
diff_add_bg = "#102010"
diff_delete_bg = "#201010"
diff_change_bg = "#101020"
diff_text_bg = "#303050"
"##,
        )
        .unwrap();
        let ext = load_theme("wave2a", dir.path(), true).unwrap();
        assert_eq!(ext.fg, Color::Rgb(0xE0, 0xE0, 0xE0));
        assert_eq!(ext.visual_bg, Color::Rgb(0x11, 0x22, 0x33));
        assert_eq!(ext.divider_fg, Color::Rgb(0x22, 0x33, 0x44));
        assert_eq!(ext.tabline_fg, Color::Rgb(0x33, 0x44, 0x55));
        assert_eq!(ext.tabline_bg, Color::Rgb(0x44, 0x55, 0x66));
        assert_eq!(ext.tabline_active_fg, Color::Rgb(0x55, 0x66, 0x77));
        assert_eq!(ext.tabline_active_bg, Color::Rgb(0x66, 0x77, 0x88));
        assert_eq!(ext.statusline_inactive_fg, Color::Rgb(0x77, 0x88, 0x99));
        assert_eq!(ext.statusline_inactive_bg, Color::Rgb(0x88, 0x99, 0xAA));
        assert_eq!(ext.diff_add_bg, Color::Rgb(0x10, 0x20, 0x10));
        assert_eq!(ext.diff_delete_bg, Color::Rgb(0x20, 0x10, 0x10));
        assert_eq!(ext.diff_change_bg, Color::Rgb(0x10, 0x10, 0x20));
        assert_eq!(ext.diff_text_bg, Color::Rgb(0x30, 0x30, 0x50));

        fs::write(
            dir.path().join("bad_diff.toml"),
            "diff_add_bg = \"not-hex\"\n",
        )
        .unwrap();
        assert!(matches!(
            load_theme("bad_diff", dir.path(), true),
            Err(ThemeError::InvalidColor {
                field: "diff_add_bg",
                ..
            })
        ));
    }

    #[test]
    fn syntax_table_overrides_groups() {
        let mut theme = builtin_catppuccin_mocha(true);
        let file: ThemeFile = toml::from_str(
            "[syntax]\nkeyword = \"#010203\"\ncomment = \"#0A0B0C\"\nstring = \"none\"\n",
        )
        .unwrap();
        apply_theme_file(&mut theme, &file).unwrap();
        assert_eq!(
            theme.syntax.get(HighlightGroup::Keyword).unwrap().fg,
            Some(Color::Rgb(1, 2, 3))
        );
        // Overriding the color keeps the group's modifiers (comments stay italic).
        let comment = theme.syntax.get(HighlightGroup::Comment).unwrap();
        assert_eq!(comment.fg, Some(Color::Rgb(10, 11, 12)));
        assert_eq!(comment.modifiers, CellModifiers::ITALIC);
        assert_eq!(theme.syntax.get(HighlightGroup::String), None);

        let bad: ThemeFile = toml::from_str("[syntax]\nnot_a_group = \"#000000\"\n").unwrap();
        assert_eq!(
            apply_theme_file(&mut theme, &bad),
            Err(ThemeError::UnknownSyntaxGroup("not_a_group".into()))
        );
    }

    #[test]
    fn file_icons_table_overrides_kinds() {
        let mut theme = builtin_catppuccin_mocha(true);
        let default_md = theme.file_icons.get(FileIconKind::Markdown);
        let file: ThemeFile = toml::from_str("[file_icons]\nrust = \"#010203\"\n").unwrap();
        apply_theme_file(&mut theme, &file).unwrap();
        assert_eq!(
            theme.file_icons.get(FileIconKind::Rust),
            Color::Rgb(1, 2, 3)
        );
        assert_eq!(theme.file_icons.get(FileIconKind::Markdown), default_md);

        let bad: ThemeFile = toml::from_str("[file_icons]\nnope = \"#000000\"\n").unwrap();
        assert_eq!(
            apply_theme_file(&mut theme, &bad),
            Err(ThemeError::UnknownFileIconKind("nope".into()))
        );
    }
}
