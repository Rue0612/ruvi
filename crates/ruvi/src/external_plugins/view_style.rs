//! The theme colors and text attributes of plugin text styles, shared by
//! windows ([`super::views`]) and the home screen ([`super::home`]).

use ruvi_protocols::plugin::{Span, Style};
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
        Style::Background => theme.bg,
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

/// The colors of `span` over `bg`, with `color` giving each style's: its
/// text's, the one behind it, and its attributes. Text in the screen's
/// background color is drawn in reverse video when the theme leaves that
/// color to the terminal, where it has no name.
pub(super) fn span_cell(
    span: &Span,
    bg: Color,
    theme: &UiTheme,
    color: impl Fn(Style, &UiTheme) -> Color,
) -> (Color, Color, CellModifiers) {
    let (fg, modifiers) = (color(span.style, theme), span_modifiers(span.style));
    let bg = span.bg.map_or(bg, |style| color(style, theme));
    if span.style == Style::Background && fg == Color::Reset {
        return (bg, Color::Reset, modifiers | CellModifiers::REVERSE);
    }
    (fg, bg, modifiers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_in_the_background_color_needs_no_named_color() {
        let mut theme = UiTheme::default();
        let span = Span {
            text: "h".into(),
            style: Style::Background,
            bg: Some(Style::Brand),
        };
        let brand = style_color(Style::Brand, &theme);
        let dark = Color::Rgb(1, 2, 3);
        theme.bg = dark;
        let cell = span_cell(&span, theme.bg, &theme, style_color);
        assert_eq!(cell, (dark, brand, CellModifiers::NONE));
        theme.bg = Color::Reset;
        let cell = span_cell(&span, theme.bg, &theme, style_color);
        assert_eq!(cell, (brand, Color::Reset, CellModifiers::REVERSE));
    }
}
