//! The theme colors and text attributes of plugin text styles, shared by
//! windows ([`super::views`]) and the home screen ([`super::home`]).

use ruvi_protocols::plugin::Style;
use ruvi_tui::ui::PluginRole;
use ruvi_tui::ui::{CellModifiers, Color, UiTheme};

/// The theme color of a text style.
pub(super) const fn style_color(style: Style, theme: &UiTheme) -> Color {
    match style {
        Style::Normal => theme.float_fg,
        Style::Title => theme.float_title_fg,
        Style::Muted => theme.plugin_fg(PluginRole::Muted),
        Style::Accent => theme.plugin_fg(PluginRole::Accent),
        Style::Key => theme.plugin_fg(PluginRole::Key),
        Style::Ok => theme.plugin_fg(PluginRole::Ok),
        Style::Warn => theme.plugin_fg(PluginRole::Warn),
        Style::Error => theme.plugin_fg(PluginRole::Error),
        Style::Info => theme.plugin_fg(PluginRole::Info),
        Style::Brand => theme.plugin_fg(PluginRole::Brand),
        Style::BrandDark => theme.plugin_fg(PluginRole::BrandDark),
        Style::Background => theme.float_bg,
    }
}

/// Titles are bold; every other style is plain.
pub(super) fn span_modifiers(style: Style) -> CellModifiers {
    if style == Style::Title {
        CellModifiers::BOLD
    } else {
        CellModifiers::NONE
    }
}
