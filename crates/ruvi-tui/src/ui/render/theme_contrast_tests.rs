//! WCAG 2.2 contrast of the built-in `high-contrast` theme, and backgrounds
//! that must be told apart in every built-in theme.

use super::*;
use crate::ui::render::substitute_preview;

#[path = "theme_contrast_pairs.rs"]
mod pairs;
use pairs::{audited_chrome_text_pairs, audited_editor_text_pairs, audited_syntax_pairs};

const WCAG_AA_TEXT: f64 = 4.5;
const WCAG_AA_NON_TEXT: f64 = 3.0;
const WCAG_AAA_TEXT: f64 = 7.0;
const WCAG_HC_BOUNDARY: f64 = 4.5;

/// Least contrast between two states next to each other, such as a selection
/// on the cursor line.
const STATE_CONTRAST: f64 = 1.3;
const HC_STATE_CONTRAST: f64 = 2.0;

const HIGH_CONTRAST_BASE: Color = Color::Rgb(0, 0, 0);
const HIGH_CONTRAST_FOLDED_BG: Color = Color::Rgb(28, 36, 56);

fn srgb_to_linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(color: Color) -> f64 {
    let Color::Rgb(r, g, b) = color else {
        panic!("expected opaque RGB color for contrast check, got {color:?}");
    };
    0.2126 * srgb_to_linear(r) + 0.7152 * srgb_to_linear(g) + 0.0722 * srgb_to_linear(b)
}

fn contrast_ratio(a: Color, b: Color) -> f64 {
    let l1 = relative_luminance(a);
    let l2 = relative_luminance(b);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn assert_min_contrast(theme_name: &str, pairs: &[(&str, Color, Color)], min_ratio: f64) {
    let mut failures = Vec::new();
    for &(label, a, b) in pairs {
        let ratio = contrast_ratio(a, b);
        if ratio < min_ratio {
            failures.push(format!(
                "  {label}: {ratio:.2}:1 < {min_ratio:.1}:1 ({a:?} vs {b:?})"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{theme_name} failed WCAG contrast check ({min_ratio:.1}:1):\n{}",
        failures.join("\n")
    );
}

fn opaque_high_contrast() -> UiTheme {
    let mut theme = UiTheme::high_contrast_transparent();
    theme.bg = HIGH_CONTRAST_BASE;
    theme.cmdline_bg = HIGH_CONTRAST_BASE;
    theme.folded_bg = HIGH_CONTRAST_FOLDED_BG;
    theme
}

fn audited_ui_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let mut pairs = audited_editor_text_pairs(theme);
    pairs.extend(audited_tabline_text_pairs(theme));
    pairs.extend(audited_chrome_text_pairs(theme));
    pairs
}

fn audited_tabline_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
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

fn audited_nontext_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let t = theme;
    let chat_selected = t.chat_selected_bg();
    let (scope, map) = (t.indent_scope_fg, &t.map);
    vec![
        ("divider_fg on bg", t.divider_fg, t.bg),
        ("indent_guide_fg on bg", t.indent_guide_fg, t.bg),
        ("indent_scope_fg on bg", scope, t.bg),
        ("indent_scope_fg on map.node_bg", scope, map.node_bg),
        ("indent_scope_fg on map.selected_bg", scope, map.selected_bg),
        ("whitespace_fg on bg", t.whitespace_fg, t.bg),
        ("tilde_fg on bg", t.tilde_fg, t.bg),
        ("map.link_fg on bg", map.link_fg, t.bg),
        ("map.link_fg on float_bg", map.link_fg, t.float_bg),
        ("map.selected_bg on bg", map.selected_bg, t.bg),
        ("visual_bg on bg", t.visual_bg, t.bg),
        (
            "dialog_selected_bg on float_bg",
            t.dialog_selected_bg,
            t.float_bg,
        ),
        (
            "tabline.active_bg on tabline.bg",
            t.tabline.active_bg,
            t.tabline.bg,
        ),
        (
            "tabline.hover_bg on tabline.bg",
            t.tabline.hover_bg,
            t.tabline.bg,
        ),
        (
            "tabline.indicator_fg on tabline.active_bg",
            t.tabline.indicator_fg,
            t.tabline.active_bg,
        ),
        (
            "tabline.inactive_indicator_fg on tabline.bg",
            t.tabline.inactive_indicator_fg,
            t.tabline.bg,
        ),
        (
            "tabline.inactive_indicator_fg on tabline.hover_bg",
            t.tabline.inactive_indicator_fg,
            t.tabline.hover_bg,
        ),
        ("float_border_fg on bg", t.float_border_fg, t.bg),
        ("chat_selected_bg on float_bg", chat_selected, t.float_bg),
        ("chat_selected_bg on bg", chat_selected, t.bg),
    ]
}

/// Regression: the cursor line and the selection once had almost the same
/// background, so a selection inside one line could not be seen.
#[test]
fn a_selected_state_differs_from_the_state_around_it() {
    for (name, theme, least) in [
        (
            "catppuccin-mocha",
            UiTheme::catppuccin_mocha_transparent(),
            STATE_CONTRAST,
        ),
        ("high-contrast", opaque_high_contrast(), HC_STATE_CONTRAST),
    ] {
        let pairs = [("visual on cursorline", theme.visual_bg, theme.cursorline_bg)];
        assert_min_contrast(name, &pairs, least);
    }
    let catppuccin = UiTheme::catppuccin_mocha_transparent();
    assert_min_contrast(
        "catppuccin-mocha",
        &[(
            "map selected",
            catppuccin.map.selected_bg,
            catppuccin.map.node_bg,
        )],
        STATE_CONTRAST,
    );
    let theme = opaque_high_contrast();
    assert_min_contrast(
        "high-contrast",
        &[("map selected", theme.map.selected_bg, theme.map.node_bg)],
        WCAG_AA_NON_TEXT,
    );
    let chat = [(
        "chat selected",
        theme.chat_selected_bg(),
        theme.chat_panel_bg(),
    )];
    assert_min_contrast("high-contrast", &chat, HC_STATE_CONTRAST);
}

#[test]
fn catppuccin_mocha_flow_map_meets_wcag_aa_contrast() {
    const CATPPUCCIN_BASE: Color = Color::Rgb(30, 30, 46); // Base #1E1E2E
    let t = UiTheme::catppuccin_mocha_transparent();
    let (scope, map, sel) = (t.indent_scope_fg, &t.map, t.dialog_selected_bg);
    let text_pairs = [
        ("map.selected_fg on sel", map.selected_fg, map.selected_bg),
        ("fg on map.node_bg", t.fg, map.node_bg),
        ("fg on map.selected_bg", t.fg, map.selected_bg),
        ("indent_scope_fg on base", scope, CATPPUCCIN_BASE),
        ("fg on dialog_selected_bg", t.fg, sel),
        ("dialog_key_fg on dialog_selected_bg", t.dialog_key_fg, sel),
    ];
    assert_min_contrast("catppuccin-mocha flow text", &text_pairs, WCAG_AA_TEXT);

    let nontext_pairs = [
        ("map.link_fg on base", map.link_fg, CATPPUCCIN_BASE),
        ("map.link_fg on float_bg", map.link_fg, t.float_bg),
        ("indent_scope_fg on map.node_bg", scope, map.node_bg),
        ("indent_scope_fg on map.selected_bg", scope, map.selected_bg),
    ];
    assert_min_contrast(
        "catppuccin-mocha flow non-text",
        &nontext_pairs,
        WCAG_AA_NON_TEXT,
    );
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

#[test]
fn high_contrast_meets_wcag_aa_and_aaa_targets() {
    let t = opaque_high_contrast();
    let tl = &t.tabline;
    assert_min_contrast(
        "high-contrast UI text",
        &audited_ui_text_pairs(&t),
        WCAG_AA_TEXT,
    );
    assert_min_contrast(
        "high-contrast syntax",
        &audited_syntax_pairs(&t),
        WCAG_AA_TEXT,
    );
    assert_min_contrast(
        "high-contrast non-text",
        &audited_nontext_pairs(&t),
        WCAG_AA_NON_TEXT,
    );

    let primary_aaa = [
        ("fg on bg", t.fg, t.bg),
        ("gutter_fg on bg", t.gutter_fg, t.bg),
        ("sign_fg on bg", t.sign_fg, t.bg),
        ("foldcolumn_fg on bg", t.foldcolumn_fg, t.bg),
        ("folded_fg on folded_bg", t.folded_fg, t.folded_bg),
        (
            "statusline_fg on statusline_bg",
            t.statusline_fg,
            t.statusline_bg,
        ),
        (
            "statusline_mode_fg on statusline_mode_bg",
            t.statusline_mode_fg,
            t.statusline_mode_bg,
        ),
        (
            "tabline.active_fg on tabline.active_bg",
            tl.active_fg,
            tl.active_bg,
        ),
        (
            "tabline.count_fg on tabline.active_bg",
            tl.count_fg,
            tl.active_bg,
        ),
        ("search_fg on search_bg", t.search_fg.unwrap(), t.search_bg),
        (
            "cursearch_fg on cursearch_bg",
            t.cursearch_fg.unwrap(),
            t.cursearch_bg,
        ),
        ("yank_fg on yank_bg", t.yank_fg, t.yank_bg),
        ("Brand on bg", t.plugin_fg(PluginRole::Brand), t.bg),
        ("BrandDark on bg", t.plugin_fg(PluginRole::BrandDark), t.bg),
    ];
    assert_min_contrast("high-contrast primary AAA", &primary_aaa, WCAG_AAA_TEXT);

    let hc_boundaries = [
        ("divider_fg on bg", t.divider_fg, t.bg),
        ("indent_guide_fg on bg", t.indent_guide_fg, t.bg),
        ("indent_scope_fg on bg", t.indent_scope_fg, t.bg),
        ("whitespace_fg on bg", t.whitespace_fg, t.bg),
        ("tilde_fg on bg", t.tilde_fg, t.bg),
        ("map.link_fg on bg", t.map.link_fg, t.bg),
        ("float_border_fg on bg", t.float_border_fg, t.bg),
        ("tabline.active_bg on tabline.bg", tl.active_bg, tl.bg),
        (
            "tabline.indicator_fg on tabline.active_bg",
            tl.indicator_fg,
            tl.active_bg,
        ),
        (
            "tabline.inactive_indicator_fg on tabline.bg",
            tl.inactive_indicator_fg,
            tl.bg,
        ),
    ];
    assert_min_contrast("high-contrast boundaries", &hc_boundaries, WCAG_HC_BOUNDARY);
}

#[test]
fn context_menu_meets_wcag_aa_contrast() {
    const CATPPUCCIN_BASE: Color = Color::Rgb(30, 30, 46);
    for (name, t, base) in [
        (
            "catppuccin-mocha",
            UiTheme::catppuccin_mocha_transparent(),
            CATPPUCCIN_BASE,
        ),
        ("high-contrast", opaque_high_contrast(), HIGH_CONTRAST_BASE),
    ] {
        let sel = t.dialog_selected_bg;
        let text = [
            ("float_title_fg on float_bg", t.float_title_fg, t.float_bg),
            ("float_fg on float_bg", t.float_fg, t.float_bg),
            ("float_fg on sel", t.float_fg, sel),
            ("dialog_key_fg on float_bg", t.dialog_key_fg, t.float_bg),
            ("dialog_key_fg on sel", t.dialog_key_fg, sel),
        ];
        assert_min_contrast(name, &text, WCAG_AA_TEXT);
        let nontext = [
            ("float_border_fg on float_bg", t.float_border_fg, t.float_bg),
            ("float_border_fg on sel", t.float_border_fg, sel),
            ("float_border_fg on base", t.float_border_fg, base),
        ];
        assert_min_contrast(name, &nontext, WCAG_AA_NON_TEXT);
    }
}

#[test]
fn substitute_preview_meets_wcag_aa_contrast() {
    for t in [UiTheme::default(), opaque_high_contrast()] {
        let pairs = [
            ("quiet text", substitute_preview::quiet(&t), t.float_bg),
            ("new text", t.float_bg, t.git.added),
        ];
        assert_min_contrast("substitute preview", &pairs, WCAG_AA_TEXT);
    }
}

#[test]
fn inlay_hints_meet_wcag_aa_contrast() {
    for (name, t) in [
        ("catppuccin-mocha", UiTheme::catppuccin_mocha_transparent()),
        ("high-contrast", opaque_high_contrast()),
    ] {
        let pairs = [(
            "inlay_hint_fg on inlay_hint_bg",
            t.inlay_hint_fg,
            t.inlay_hint_bg,
        )];
        assert_min_contrast(name, &pairs, WCAG_AA_TEXT);
    }
}
