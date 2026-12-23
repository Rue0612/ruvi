//! Plugin colors in a theme file (decision 0033): the shared `plugin_*_fg`
//! roles and the per-plugin `[plugin.<name>]` tables. Roles a theme leaves
//! out stay unset, and ruvi derives them from the theme's general colors.

use std::collections::BTreeMap;

use ruvi_tui::ui::{Color, PluginColors, UiTheme};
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

/// The `[plugin.<name>]` tables of a theme file, by plugin name.
pub type PluginTables = BTreeMap<String, PluginThemeFile>;

#[cfg(test)]
#[path = "theme_plugin_tests.rs"]
mod tests;
