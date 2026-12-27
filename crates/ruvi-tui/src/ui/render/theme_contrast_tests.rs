//! WCAG 2.2 contrast of the built-in `high-contrast` theme, and backgrounds
//! that must be told apart in every built-in theme.

use super::*;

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

fn audited_editor_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let chat_panel = theme.chat_panel_bg();
    let chat_selected = theme.chat_selected_bg();
    vec![
        ("fg on bg", theme.fg, theme.bg),
        ("fg on cursorline_bg", theme.fg, theme.cursorline_bg),
        ("fg on visual_bg", theme.fg, theme.visual_bg),
        ("gutter_fg on bg", theme.gutter_fg, theme.bg),
        (
            "gutter_fg on cursorline_bg",
            theme.gutter_fg,
            theme.cursorline_bg,
        ),
        (
            "gutter_active_fg on cursorline_bg",
            theme.gutter_active_fg,
            theme.cursorline_bg,
        ),
        ("sign_fg on bg", theme.sign_fg, theme.bg),
        ("sign_fg on float_bg", theme.sign_fg, theme.float_bg),
        (
            "PluginRole::Muted on chat_panel_bg",
            theme.plugin_fg(PluginRole::Muted),
            chat_panel,
        ),
        (
            "PluginRole::Muted on chat_selected_bg",
            theme.plugin_fg(PluginRole::Muted),
            chat_selected,
        ),
        ("foldcolumn_fg on bg", theme.foldcolumn_fg, theme.bg),
        (
            "foldcolumn_fg on cursorline_bg",
            theme.foldcolumn_fg,
            theme.cursorline_bg,
        ),
        (
            "which_key_separator_fg on float_bg",
            theme.which_key_separator_fg,
            theme.float_bg,
        ),
        ("folded_fg on folded_bg", theme.folded_fg, theme.folded_bg),
        ("search_fg on search_bg", theme.search_fg, theme.search_bg),
        (
            "cursearch_fg on cursearch_bg",
            theme.cursearch_fg,
            theme.cursearch_bg,
        ),
        ("yank_fg on yank_bg", theme.yank_fg, theme.yank_bg),
    ]
}

fn audited_tabline_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    vec![
        (
            "tabline.fg on tabline.bg",
            theme.tabline.fg,
            theme.tabline.bg,
        ),
        (
            "tabline.fg on tabline.hover_bg",
            theme.tabline.fg,
            theme.tabline.hover_bg,
        ),
        (
            "tabline.active_fg on tabline.active_bg",
            theme.tabline.active_fg,
            theme.tabline.active_bg,
        ),
        (
            "tabline.count_fg on tabline.active_bg",
            theme.tabline.count_fg,
            theme.tabline.active_bg,
        ),
        (
            "tabline.hidden_fg on tabline.fill_bg",
            theme.tabline.hidden_fg,
            theme.tabline.fill_bg,
        ),
        (
            "tabline.close_fg on tabline.active_bg",
            theme.tabline.close_fg,
            theme.tabline.active_bg,
        ),
    ]
}

fn audited_chrome_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    vec![
        (
            "map.selected_fg on map.selected_bg",
            theme.map.selected_fg,
            theme.map.selected_bg,
        ),
        ("fg on map.node_bg", theme.fg, theme.map.node_bg),
        ("fg on map.selected_bg", theme.fg, theme.map.selected_bg),
        ("indent_scope_fg on bg", theme.indent_scope_fg, theme.bg),
        (
            "map.group_fg on map.node_bg",
            theme.map.group_fg,
            theme.map.node_bg,
        ),
        (
            "fg on dialog_selected_bg",
            theme.fg,
            theme.dialog_selected_bg,
        ),
        (
            "dialog_key_fg on dialog_selected_bg",
            theme.dialog_key_fg,
            theme.dialog_selected_bg,
        ),
        (
            "float_fg on dialog_selected_bg",
            theme.float_fg,
            theme.dialog_selected_bg,
        ),
        (
            "statusline_fg on statusline_bg",
            theme.statusline_fg,
            theme.statusline_bg,
        ),
        (
            "statusline_mode_fg on statusline_mode_bg",
            theme.statusline_mode_fg,
            theme.statusline_mode_bg,
        ),
        (
            "statusline_devinfo_fg on statusline_devinfo_bg",
            theme.statusline_devinfo_fg,
            theme.statusline_devinfo_bg,
        ),
        (
            "diagnostic_error_fg on diagnostic_error_bg",
            theme.diagnostic_error_fg,
            theme.diagnostic_error_bg,
        ),
        (
            "diagnostic_warn_fg on diagnostic_warn_bg",
            theme.diagnostic_warn_fg,
            theme.diagnostic_warn_bg,
        ),
        (
            "diagnostic_info_fg on diagnostic_info_bg",
            theme.diagnostic_info_fg,
            theme.diagnostic_info_bg,
        ),
        (
            "diagnostic_hint_fg on diagnostic_hint_bg",
            theme.diagnostic_hint_fg,
            theme.diagnostic_hint_bg,
        ),
        (
            "PluginRole::Brand on bg",
            theme.plugin_fg(PluginRole::Brand),
            theme.bg,
        ),
        (
            "PluginRole::BrandDark on bg",
            theme.plugin_fg(PluginRole::BrandDark),
            theme.bg,
        ),
        (
            "PluginRole::BrandDark on float_bg",
            theme.plugin_fg(PluginRole::BrandDark),
            theme.float_bg,
        ),
    ]
}

fn audited_syntax_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let surfaces = [
        ("bg", theme.bg),
        ("cursorline_bg", theme.cursorline_bg),
        ("visual_bg", theme.visual_bg),
        ("diff.add_bg", theme.diff.add_bg),
        ("diff.delete_bg", theme.diff.delete_bg),
        ("diff.change_bg", theme.diff.change_bg),
        ("diff.text_bg", theme.diff.text_bg),
    ];
    let groups = [
        HighlightGroup::Comment,
        HighlightGroup::Punctuation,
        HighlightGroup::Function,
        HighlightGroup::Keyword,
        HighlightGroup::Operator,
        HighlightGroup::String,
        HighlightGroup::Number,
        HighlightGroup::Type,
        HighlightGroup::Macro,
        HighlightGroup::Constructor,
        HighlightGroup::VariableBuiltin,
        HighlightGroup::Parameter,
        HighlightGroup::Property,
    ];
    let mut out = Vec::new();
    for group in groups {
        let fg = theme
            .syntax
            .get(group)
            .and_then(|st| st.fg)
            .unwrap_or(theme.fg);
        for &(surf_name, bg) in &surfaces {
            out.push((surf_name, fg, bg));
        }
    }
    out
}

fn audited_nontext_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let chat_selected = theme.chat_selected_bg();
    let (scope, map) = (theme.indent_scope_fg, &theme.map);
    vec![
        ("divider_fg on bg", theme.divider_fg, theme.bg),
        ("indent_guide_fg on bg", theme.indent_guide_fg, theme.bg),
        ("indent_scope_fg on bg", scope, theme.bg),
        ("indent_scope_fg on map.node_bg", scope, map.node_bg),
        ("indent_scope_fg on map.selected_bg", scope, map.selected_bg),
        ("whitespace_fg on bg", theme.whitespace_fg, theme.bg),
        ("tilde_fg on bg", theme.tilde_fg, theme.bg),
        ("map.link_fg on bg", map.link_fg, theme.bg),
        ("map.link_fg on float_bg", map.link_fg, theme.float_bg),
        ("map.selected_bg on bg", map.selected_bg, theme.bg),
        ("visual_bg on bg", theme.visual_bg, theme.bg),
        (
            "dialog_selected_bg on float_bg",
            theme.dialog_selected_bg,
            theme.float_bg,
        ),
        (
            "tabline.active_bg on tabline.bg",
            theme.tabline.active_bg,
            theme.tabline.bg,
        ),
        (
            "tabline.hover_bg on tabline.bg",
            theme.tabline.hover_bg,
            theme.tabline.bg,
        ),
        (
            "tabline.indicator_fg on tabline.active_bg",
            theme.tabline.indicator_fg,
            theme.tabline.active_bg,
        ),
        (
            "tabline.inactive_indicator_fg on tabline.bg",
            theme.tabline.inactive_indicator_fg,
            theme.tabline.bg,
        ),
        ("float_border_fg on bg", theme.float_border_fg, theme.bg),
        (
            "chat_selected_bg on float_bg",
            chat_selected,
            theme.float_bg,
        ),
        ("chat_selected_bg on bg", chat_selected, theme.bg),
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
    let theme = UiTheme::catppuccin_mocha_transparent();
    let muted = theme.plugin_fg(PluginRole::Muted);
    let (scope, map, dsel) = (theme.indent_scope_fg, &theme.map, theme.dialog_selected_bg);
    let text_pairs = [
        (
            "map.selected_fg on selected_bg",
            map.selected_fg,
            map.selected_bg,
        ),
        ("fg on map.node_bg", theme.fg, map.node_bg),
        ("fg on map.selected_bg", theme.fg, map.selected_bg),
        ("indent_scope_fg on base", scope, CATPPUCCIN_BASE),
        ("fg on dialog_selected_bg", theme.fg, dsel),
        (
            "dialog_key_fg on dialog_selected_bg",
            theme.dialog_key_fg,
            dsel,
        ),
        ("Muted on chat_selected_bg", muted, theme.chat_selected_bg()),
        ("Muted on chat_panel_bg", muted, theme.chat_panel_bg()),
        ("Muted on Base", muted, CATPPUCCIN_BASE),
        ("Muted on float_bg", muted, theme.float_bg),
    ];
    assert_min_contrast("catppuccin-mocha flow text", &text_pairs, WCAG_AA_TEXT);

    let nontext_pairs = [
        ("map.link_fg on base", map.link_fg, CATPPUCCIN_BASE),
        ("map.link_fg on float_bg", map.link_fg, theme.float_bg),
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
fn high_contrast_meets_wcag_aa_and_aaa_targets() {
    let theme = opaque_high_contrast();
    assert_min_contrast(
        "high-contrast UI text",
        &audited_ui_text_pairs(&theme),
        WCAG_AA_TEXT,
    );
    assert_min_contrast(
        "high-contrast syntax",
        &audited_syntax_pairs(&theme),
        WCAG_AA_TEXT,
    );
    assert_min_contrast(
        "high-contrast non-text",
        &audited_nontext_pairs(&theme),
        WCAG_AA_NON_TEXT,
    );

    let primary_aaa = [
        ("fg on bg", theme.fg, theme.bg),
        ("gutter_fg on bg", theme.gutter_fg, theme.bg),
        ("sign_fg on bg", theme.sign_fg, theme.bg),
        ("foldcolumn_fg on bg", theme.foldcolumn_fg, theme.bg),
        ("folded_fg on folded_bg", theme.folded_fg, theme.folded_bg),
        (
            "statusline_fg on statusline_bg",
            theme.statusline_fg,
            theme.statusline_bg,
        ),
        (
            "statusline_mode_fg on statusline_mode_bg",
            theme.statusline_mode_fg,
            theme.statusline_mode_bg,
        ),
        (
            "tabline.active_fg on tabline.active_bg",
            theme.tabline.active_fg,
            theme.tabline.active_bg,
        ),
        (
            "tabline.count_fg on tabline.active_bg",
            theme.tabline.count_fg,
            theme.tabline.active_bg,
        ),
        ("search_fg on search_bg", theme.search_fg, theme.search_bg),
        (
            "cursearch_fg on cursearch_bg",
            theme.cursearch_fg,
            theme.cursearch_bg,
        ),
        ("yank_fg on yank_bg", theme.yank_fg, theme.yank_bg),
        ("Brand on bg", theme.plugin_fg(PluginRole::Brand), theme.bg),
        (
            "BrandDark on bg",
            theme.plugin_fg(PluginRole::BrandDark),
            theme.bg,
        ),
    ];
    assert_min_contrast("high-contrast primary AAA", &primary_aaa, WCAG_AAA_TEXT);

    let hc_boundaries = [
        ("divider_fg on bg", theme.divider_fg, theme.bg),
        ("indent_guide_fg on bg", theme.indent_guide_fg, theme.bg),
        ("indent_scope_fg on bg", theme.indent_scope_fg, theme.bg),
        ("whitespace_fg on bg", theme.whitespace_fg, theme.bg),
        ("tilde_fg on bg", theme.tilde_fg, theme.bg),
        ("map.link_fg on bg", theme.map.link_fg, theme.bg),
        ("float_border_fg on bg", theme.float_border_fg, theme.bg),
        (
            "tabline.active_bg on tabline.bg",
            theme.tabline.active_bg,
            theme.tabline.bg,
        ),
        (
            "tabline.indicator_fg on tabline.active_bg",
            theme.tabline.indicator_fg,
            theme.tabline.active_bg,
        ),
        (
            "tabline.inactive_indicator_fg on tabline.bg",
            theme.tabline.inactive_indicator_fg,
            theme.tabline.bg,
        ),
    ];
    assert_min_contrast("high-contrast boundaries", &hc_boundaries, WCAG_HC_BOUNDARY);
}
