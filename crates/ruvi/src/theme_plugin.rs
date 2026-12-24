//! Plugin colors in a theme file (decision 0033): the shared `plugin_*_fg`
//! roles and the per-plugin `[plugin.<name>]` tables. Each set gives all
//! seven style roles or none; ruvi derives a set left out, and ignores an
//! incomplete one with a warning. The two logo roles are optional.

use std::collections::BTreeMap;

use ruvi_tui::ui::{Color, PluginColors, PluginRole, UiTheme};
use serde::{Deserialize, Serialize};

use super::theme_color::parse_color;
use super::{ThemeError, ThemeFile};

/// One plugin's own colors (`[plugin.<name>]`), with the role names of the
/// shared `plugin_*_fg` keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[expect(
    clippy::struct_field_names,
    reason = "the field names are the theme file's keys"
)]
pub struct PluginThemeFile {
    /// Highlighted text.
    pub accent_fg: Option<String>,
    /// Key names in legends.
    pub key_fg: Option<String>,
    /// Secondary text.
    pub muted_fg: Option<String>,
    /// Something went well.
    pub ok_fg: Option<String>,
    /// Needs attention.
    pub warn_fg: Option<String>,
    /// Failed.
    pub error_fg: Option<String>,
    /// Neutral information.
    pub info_fg: Option<String>,
    /// The brand color.
    pub brand_fg: Option<String>,
    /// The darker brand color.
    pub brand_dark_fg: Option<String>,
}

/// Sets `target` when `raw` holds a color.
fn set(
    target: &mut Option<Color>,
    raw: Option<&String>,
    field: &'static str,
) -> Result<(), ThemeError> {
    if let Some(value) = raw {
        *target = Some(parse_color(value, field)?);
    }
    Ok(())
}

/// Applies the roles in `raw` over `colors`.
fn apply_roles(
    colors: &mut PluginColors,
    raw: [Option<&String>; 9],
    fields: [&'static str; 9],
) -> Result<(), ThemeError> {
    let targets = [
        &mut colors.accent_fg,
        &mut colors.key_fg,
        &mut colors.muted_fg,
        &mut colors.ok_fg,
        &mut colors.warn_fg,
        &mut colors.error_fg,
        &mut colors.info_fg,
        &mut colors.brand_fg,
        &mut colors.brand_dark_fg,
    ];
    for ((target, value), field) in targets.into_iter().zip(raw).zip(fields) {
        set(target, value, field)?;
    }
    Ok(())
}

/// Applies the shared roles and the per-plugin tables `file` sets; a
/// per-plugin table adds to the one the parent theme set for that plugin.
pub(super) fn apply_plugin_colors(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    apply_roles(
        &mut theme.plugin,
        [
            file.plugin_accent_fg.as_ref(),
            file.plugin_key_fg.as_ref(),
            file.plugin_muted_fg.as_ref(),
            file.plugin_ok_fg.as_ref(),
            file.plugin_warn_fg.as_ref(),
            file.plugin_error_fg.as_ref(),
            file.plugin_info_fg.as_ref(),
            file.plugin_brand_fg.as_ref(),
            file.plugin_brand_dark_fg.as_ref(),
        ],
        [
            "plugin_accent_fg",
            "plugin_key_fg",
            "plugin_muted_fg",
            "plugin_ok_fg",
            "plugin_warn_fg",
            "plugin_error_fg",
            "plugin_info_fg",
            "plugin_brand_fg",
            "plugin_brand_dark_fg",
        ],
    )?;
    set(
        &mut theme.transcript.panel_bg,
        file.transcript_panel_bg.as_ref(),
        "transcript_panel_bg",
    )?;
    set(
        &mut theme.transcript.selected_bg,
        file.transcript_selected_bg.as_ref(),
        "transcript_selected_bg",
    )?;
    for (name, table) in file.plugin.iter().flatten() {
        let colors = theme.plugin_themes.entry(name.clone()).or_default();
        apply_roles(
            colors,
            [
                table.accent_fg.as_ref(),
                table.key_fg.as_ref(),
                table.muted_fg.as_ref(),
                table.ok_fg.as_ref(),
                table.warn_fg.as_ref(),
                table.error_fg.as_ref(),
                table.info_fg.as_ref(),
                table.brand_fg.as_ref(),
                table.brand_dark_fg.as_ref(),
            ],
            [
                "plugin.accent_fg",
                "plugin.key_fg",
                "plugin.muted_fg",
                "plugin.ok_fg",
                "plugin.warn_fg",
                "plugin.error_fg",
                "plugin.info_fg",
                "plugin.brand_fg",
                "plugin.brand_dark_fg",
            ],
        )?;
    }
    Ok(())
}

/// The roles a set of plugin colors gives all of or none of, with their
/// keys in a `[plugin.<name>]` table; the logo roles are optional.
const STYLE_ROLES: [(PluginRole, &str); 7] = [
    (PluginRole::Accent, "accent_fg"),
    (PluginRole::Key, "key_fg"),
    (PluginRole::Muted, "muted_fg"),
    (PluginRole::Ok, "ok_fg"),
    (PluginRole::Warn, "warn_fg"),
    (PluginRole::Error, "error_fg"),
    (PluginRole::Info, "info_fg"),
];

/// The keys `colors` leaves out when it gives some style roles but not all.
fn missing_roles(colors: &PluginColors) -> Option<Vec<&'static str>> {
    let missing: Vec<&'static str> = STYLE_ROLES
        .iter()
        .filter(|(role, _)| colors.get(*role).is_none())
        .map(|(_, key)| *key)
        .collect();
    (!missing.is_empty() && missing.len() < STYLE_ROLES.len()).then_some(missing)
}

/// Ignores each incomplete set of plugin colors in `theme`, logo colors
/// included, so ruvi derives it, and returns the line that names theme `name`, the set and the keys
/// it lacks.
pub(super) fn drop_incomplete(theme: &mut UiTheme, name: &str) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(missing) = missing_roles(&theme.plugin) {
        theme.plugin = UiTheme::default().plugin;
        let keys: Vec<String> = missing.iter().map(|key| format!("plugin_{key}")).collect();
        parts.push(format!(
            "plugin_* keys lack {}, so the shared plugin colors are ignored",
            keys.join(", ")
        ));
    }
    let chat = &theme.transcript;
    if chat.panel_bg.is_some() != chat.selected_bg.is_some() {
        let missing = if chat.panel_bg.is_none() {
            "transcript_panel_bg"
        } else {
            "transcript_selected_bg"
        };
        theme.transcript = ruvi_tui::ui::ChatColors::UNSET;
        parts.push(format!(
            "transcript_* keys lack {missing}, so the chat colors are ignored"
        ));
    }
    theme.plugin_themes.retain(|plugin, colors| {
        let Some(missing) = missing_roles(colors) else {
            return true;
        };
        parts.push(format!(
            "[plugin.{plugin}] lacks {}, so the table is ignored",
            missing.join(", ")
        ));
        false
    });
    if parts.is_empty() {
        return None;
    }
    let line = format!("theme {name}: {}", parts.join("; "));
    tracing::warn!("{line}");
    Some(line)
}

/// The `[plugin.<name>]` tables of a theme file, by plugin name.
pub type PluginTables = BTreeMap<String, PluginThemeFile>;

#[cfg(test)]
#[path = "theme_plugin_tests.rs"]
mod tests;
