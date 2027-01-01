//! The theme colors and text attributes of plugin text styles, shared by
//! windows ([`super::views`]) and the home screen ([`super::home`]).

use ruvi_protocols::plugin::{Span, Style};
use ruvi_tui::ui::PluginRole;
use ruvi_tui::ui::{BlockRow, CellModifiers, Color, UiTheme};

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

/// The theme color of a text style on a selected list row.
///
/// `Style::Muted` is promoted to `theme.float_fg` so secondary text rendered
/// over `theme.cursorline_bg` still meets WCAG 2.2 SC 1.4.3 (>= 4.5:1).
pub(super) const fn selected_style_color(style: Style, theme: &UiTheme) -> Color {
    match style {
        Style::Muted => theme.float_fg,
        other => style_color(other, theme),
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
    if span.style == Style::Background {
        return background_text(bg, theme, modifiers);
    }
    (fg, bg, modifiers)
}

/// Text in the screen's background color over `bg`, or in one that reads
/// there: a light screen's is hard to read on a bright color.
fn background_text(
    bg: Color,
    theme: &UiTheme,
    modifiers: CellModifiers,
) -> (Color, Color, CellModifiers) {
    if theme.bg == Color::Reset {
        return (bg, Color::Reset, modifiers | CellModifiers::REVERSE);
    }
    (theme.background_on(bg), bg, modifiers)
}

/// Like [`span_cell`], for a selected list row: promotes `Style::Muted` to an
/// AA-contrast foreground and adds `weight`. Text with a
/// background of its own keeps both of its colors.
pub(super) fn selected_span_cell(
    span: &Span,
    look: BlockRow,
    weight: CellModifiers,
    theme: &UiTheme,
) -> (Color, Color, CellModifiers) {
    let fg = if span.bg.is_none() {
        look.fg(selected_style_color(span.style, theme))
    } else {
        style_color(span.style, theme)
    };
    let modifiers = look.weight(span_modifiers(span.style) | weight);
    let bg = span.bg.map_or(look.bg, |style| style_color(style, theme));
    if span.style == Style::Background {
        return background_text(bg, theme, modifiers);
    }
    (fg, bg, modifiers)
}

/// Like [`span_cell`], for a row of a card. A text without a background of its
/// own is as light or dark as it takes to read it on the card's ground.
pub(super) fn card_span_cell(
    span: &Span,
    look: BlockRow,
    theme: &UiTheme,
) -> (Color, Color, CellModifiers) {
    if look.is_selected() {
        return selected_span_cell(span, look, CellModifiers::NONE, theme);
    }
    let (fg, bg, modifiers) = span_cell(span, look.bg, theme, style_color);
    let own_colors = span.bg.is_some() || span.style == Style::Background;
    let fg = if own_colors { fg } else { look.readable_fg(fg) };
    (fg, bg, look.weight(modifiers))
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

    /// The `h` in the name of a plugin, on the brand's purple.
    #[test]
    fn a_light_background_as_text_gives_way_to_a_color_that_reads() {
        let mut theme = UiTheme::default();
        let light = Color::Rgb(223, 226, 232);
        let dark = Color::Rgb(21, 21, 21);
        (theme.bg, theme.fg) = (light, dark);
        (theme.statusline_mode_fg, theme.plugin.brand_fg) =
            (light, Some(Color::Rgb(226, 133, 254)));
        let span = Span {
            text: "h".into(),
            style: Style::Background,
            bg: Some(Style::Brand),
        };
        let (fg, ..) = span_cell(&span, theme.bg, &theme, style_color);
        assert_eq!(fg, dark);
    }

    #[test]
    fn selected_muted_span_uses_float_fg_and_bold() {
        let theme = UiTheme::default();
        let span = Span {
            text: "2m ago".into(),
            style: Style::Muted,
            bg: None,
        };
        let (fg, bg, modifiers) = selected_span_cell(
            &span,
            BlockRow::selected(&theme),
            CellModifiers::BOLD,
            &theme,
        );
        assert_eq!(fg, theme.float_fg);
        assert_eq!(bg, theme.dialog_selected_bg);
        assert!(modifiers.contains(CellModifiers::BOLD));
        assert!(modifiers.contains(CellModifiers::MARKED));
    }

    #[test]
    fn selected_and_card_span_cells_mark_selected_rows_only() {
        let theme = UiTheme::default();
        let span = Span {
            text: "card body".into(),
            style: Style::Normal,
            bg: None,
        };
        let selected = BlockRow::selected(&theme);
        let (_, _, sel_mods) = selected_span_cell(&span, selected, CellModifiers::NONE, &theme);
        assert_eq!(sel_mods, CellModifiers::MARKED);

        let (_, _, card_sel_mods) = card_span_cell(&span, selected, &theme);
        assert_eq!(card_sel_mods, CellModifiers::MARKED);

        let plain = BlockRow::plain(theme.card_bg());
        let (_, _, card_plain_mods) = card_span_cell(&span, plain, &theme);
        assert_eq!(card_plain_mods, CellModifiers::NONE);

        let bg_span = Span {
            text: "h".into(),
            style: Style::Background,
            bg: Some(Style::Brand),
        };
        let brand = style_color(Style::Brand, &theme);
        let (fg, bg, bg_mods) = selected_span_cell(&bg_span, selected, CellModifiers::NONE, &theme);
        assert_eq!((fg, bg), (brand, Color::Reset));
        assert_eq!(bg_mods, CellModifiers::MARKED | CellModifiers::REVERSE);

        let mut opaque = theme;
        opaque.bg = Color::Rgb(21, 21, 21);
        let (fg, bg, bg_mods) = selected_span_cell(
            &bg_span,
            BlockRow::selected(&opaque),
            CellModifiers::NONE,
            &opaque,
        );
        assert_eq!(bg, brand);
        assert_ne!(fg, bg);
        assert_eq!(bg_mods, CellModifiers::MARKED);
    }
}
