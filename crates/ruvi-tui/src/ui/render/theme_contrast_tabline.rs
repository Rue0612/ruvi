//! The tabline foregrounds, resolved per tab state as they are drawn.

use super::*;

pub(super) fn audited_tabline_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let t = &theme.tabline;
    let hover_fg = t.hover_fg();
    vec![
        ("tabline.fg on tabline.bg", t.fg, t.bg),
        ("tabline.hover_fg on tabline.hover_bg", hover_fg, t.hover_bg),
        (
            "tabline.active_fg on tabline.active_bg",
            t.active_fg,
            t.active_bg,
        ),
        (
            "tabline.count_fg on tabline.active_bg",
            TablineTheme::readable_fg(t.count_fg, t.active_fg, t.active_bg),
            t.active_bg,
        ),
        (
            "tabline.count_fg on tabline.hover_bg",
            TablineTheme::readable_fg(t.count_fg, hover_fg, t.hover_bg),
            t.hover_bg,
        ),
        (
            "tabline.count_fg on tabline.bg",
            TablineTheme::readable_fg(t.count_fg, t.fg, t.bg),
            t.bg,
        ),
        (
            "tabline.hidden_fg on tabline.fill_bg",
            t.hidden_fg,
            t.fill_bg,
        ),
        (
            "tabline.close_fg on tabline.active_bg",
            TablineTheme::readable_fg(t.close_fg, t.active_fg, t.active_bg),
            t.active_bg,
        ),
        (
            "tabline.close_fg on tabline.hover_bg",
            TablineTheme::readable_fg(t.close_fg, hover_fg, t.hover_bg),
            t.hover_bg,
        ),
        (
            "tabline.close_fg on tabline.bg",
            TablineTheme::readable_fg(t.close_fg, t.fg, t.bg),
            t.bg,
        ),
        (
            "tabline.preview_gray on tabline.active_bg",
            t.preview_gray_for(t.active_fg, t.active_bg),
            t.active_bg,
        ),
        (
            "tabline.preview_gray on tabline.hover_bg",
            t.preview_gray_for(hover_fg, t.hover_bg),
            t.hover_bg,
        ),
    ]
}

#[test]
fn catppuccin_mocha_tabline_meets_wcag_aa_contrast() {
    let theme = UiTheme::catppuccin_mocha_transparent();
    assert_min_contrast(
        "catppuccin-mocha tabline text",
        &audited_tabline_text_pairs(&theme),
        WCAG_AA_TEXT,
    );
    let t = &theme.tabline;
    let indicators = [
        (
            "tabline.indicator_fg on active_bg",
            t.indicator_fg,
            t.active_bg,
        ),
        (
            "tabline.inactive_indicator_fg on bg",
            t.inactive_indicator_fg,
            t.bg,
        ),
        (
            "tabline.inactive_indicator_fg on hover_bg",
            t.inactive_indicator_fg,
            t.hover_bg,
        ),
    ];
    assert_min_contrast(
        "catppuccin-mocha tabline indicators",
        &indicators,
        WCAG_AA_NON_TEXT,
    );
}
