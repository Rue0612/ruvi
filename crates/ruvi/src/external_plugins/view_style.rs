//! The theme colors and text attributes of plugin text styles, shared by
//! windows ([`super::views`]) and the home screen ([`super::home`]).

use ruvi_protocols::plugin::Style;
use ruvi_tui::ui::{CellModifiers, Color, UiTheme};

/// The theme color of a text style.
pub(super) const fn style_color(style: Style, theme: &UiTheme) -> Color {
    match style {
        Style::Normal => theme.float_fg,
        Style::Title => theme.float_title_fg,
        Style::Muted => theme.plugin_muted_fg,
        Style::Accent => theme.plugin_accent_fg,
        Style::Key => theme.plugin_key_fg,
        Style::Ok => theme.plugin_ok_fg,
        Style::Warn => theme.plugin_warn_fg,
        Style::Error => theme.plugin_error_fg,
        Style::Info => theme.plugin_info_fg,
        Style::Brand => theme.plugin_brand_fg,
        Style::BrandDark => theme.plugin_brand_dark_fg,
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
