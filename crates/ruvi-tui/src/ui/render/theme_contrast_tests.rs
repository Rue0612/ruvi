//! WCAG 2.2 contrast of the built-in `high-contrast` theme, and backgrounds
//! that must be told apart in every built-in theme.

use super::*;
use crate::ui::render::substitute_preview;

const WCAG_AA_TEXT: f64 = 4.5;
const WCAG_AA_NON_TEXT: f64 = 3.0;
const WCAG_AAA_TEXT: f64 = 7.0;
const WCAG_HC_BOUNDARY: f64 = 4.5;

/// Least contrast between two states next to each other, such as a selection
/// on the cursor line.
const STATE_CONTRAST: f64 = 1.3;
const HC_STATE_CONTRAST: f64 = 2.0;

const CATPPUCCIN_BASE: Color = Color::Rgb(30, 30, 46);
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
    let t = theme;
    let (cl, fb, sep) = (t.cursorline_bg, t.float_bg, t.which_key_separator_fg);
    let (muted, cp, cs) = (
        t.plugin_fg(PluginRole::Muted),
        t.chat_panel_bg(),
        t.chat_selected_bg(),
    );
    let (acc, key) = (
        t.plugin_fg(PluginRole::Accent),
        t.plugin_fg(PluginRole::Key),
    );
    vec![
        ("fg on bg", t.fg, t.bg),
        ("fg on cursorline_bg", t.fg, cl),
        ("fg on visual_bg", t.fg, t.visual_bg),
        ("gutter_fg on bg", t.gutter_fg, t.bg),
        ("gutter_fg on cursorline_bg", t.gutter_fg, cl),
        ("gutter_active_fg on cursorline_bg", t.gutter_active_fg, cl),
        ("sign_fg on bg", t.sign_fg, t.bg),
        ("sign_fg on float_bg", t.sign_fg, fb),
        ("PluginRole::Muted on chat_panel_bg", muted, cp),
        ("PluginRole::Accent on chat_panel_bg", acc, cp),
        ("PluginRole::Key on chat_panel_bg", key, cp),
        ("PluginRole::Muted on chat_selected_bg", muted, cs),
        ("foldcolumn_fg on bg", t.foldcolumn_fg, t.bg),
        ("foldcolumn_fg on cursorline_bg", t.foldcolumn_fg, cl),
        ("which_key_separator_fg on float_bg", sep, fb),
        ("folded_fg on folded_bg", t.folded_fg, t.folded_bg),
        ("search_fg on search_bg", t.search_fg.unwrap(), t.search_bg),
        (
            "cursearch_fg on cursearch_bg",
            t.cursearch_fg.unwrap(),
            t.cursearch_bg,
        ),
        ("yank_fg on yank_bg", t.yank_fg, t.yank_bg),
        (
            "inlay_hint_fg on inlay_hint_bg",
            t.inlay_hint_fg,
            t.inlay_hint_bg,
        ),
    ]
}

fn audited_tabline_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let tl = &theme.tabline;
    let active = tl.active_bg;
    vec![
        ("tabline.fg on tabline.bg", tl.fg, tl.bg),
        ("tabline.fg on tabline.fill_bg", tl.fg, tl.fill_bg),
        ("tabline.preview_gray on active", tl.preview_gray(), active),
        ("tabline.hover_text on hover", tl.hover_text(), tl.hover_bg),
        ("tabline.active_fg on active", tl.active_fg, active),
        ("tabline.hidden_fg on fill_bg", tl.hidden_fg, tl.fill_bg),
        ("tabline.close_fg on active", tl.close_fg, active),
    ]
}

fn audited_chrome_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let t = theme;
    let (sel, map) = (t.dialog_selected_bg, &t.map);
    let (brand, dark) = (
        t.plugin_fg(PluginRole::Brand),
        t.plugin_fg(PluginRole::BrandDark),
    );
    vec![
        (
            "map.selected_fg on map.selected_bg",
            map.selected_fg,
            map.selected_bg,
        ),
        ("fg on map.node_bg", t.fg, map.node_bg),
        ("fg on map.selected_bg", t.fg, map.selected_bg),
        ("indent_scope_fg on bg", t.indent_scope_fg, t.bg),
        ("map.group_fg on map.node_bg", map.group_fg, map.node_bg),
        ("fg on dialog_selected_bg", t.fg, sel),
        ("dialog_key_fg on dialog_selected_bg", t.dialog_key_fg, sel),
        ("float_fg on dialog_selected_bg", t.float_fg, sel),
        (
            "statusline_fg on statusline_bg",
            t.statusline_fg,
            t.statusline_bg,
        ),
        (
            "statusline_mode_fg on mode_bg",
            t.statusline_mode_fg,
            t.statusline_mode_bg,
        ),
        ("git.added on statusline_bg", t.git.added, t.statusline_bg),
        (
            "git.changed on statusline_bg",
            t.git.changed,
            t.statusline_bg,
        ),
        (
            "git.deleted on statusline_bg",
            t.git.deleted,
            t.statusline_bg,
        ),
        (
            "statusline_devinfo_fg on devinfo_bg",
            t.statusline_devinfo_fg,
            t.statusline_devinfo_bg,
        ),
        (
            "diagnostic_error_fg on error_bg",
            t.diagnostic_error_fg,
            t.diagnostic_error_bg,
        ),
        (
            "diagnostic_warn_fg on warn_bg",
            t.diagnostic_warn_fg,
            t.diagnostic_warn_bg,
        ),
        (
            "diagnostic_info_fg on info_bg",
            t.diagnostic_info_fg,
            t.diagnostic_info_bg,
        ),
        (
            "diagnostic_hint_fg on hint_bg",
            t.diagnostic_hint_fg,
            t.diagnostic_hint_bg,
        ),
        ("PluginRole::Brand on bg", brand, t.bg),
        ("PluginRole::BrandDark on bg", dark, t.bg),
        ("PluginRole::BrandDark on float_bg", dark, t.float_bg),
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
    let t = theme;
    let (sel, flt, chat_sel) = (t.dialog_selected_bg, t.float_bg, t.chat_selected_bg());
    let (scope, map, tl) = (t.indent_scope_fg, &t.map, &t.tabline);
    vec![
        ("divider_fg on bg", t.divider_fg, t.bg),
        ("indent_guide_fg on bg", t.indent_guide_fg, t.bg),
        ("indent_scope_fg on bg", scope, t.bg),
        ("indent_scope_fg on map.node_bg", scope, map.node_bg),
        ("indent_scope_fg on map.selected_bg", scope, map.selected_bg),
        ("whitespace_fg on bg", t.whitespace_fg, t.bg),
        ("tilde_fg on bg", t.tilde_fg, t.bg),
        ("map.link_fg on bg", map.link_fg, t.bg),
        ("map.link_fg on float_bg", map.link_fg, flt),
        ("map.selected_bg on bg", map.selected_bg, t.bg),
        ("visual_bg on bg", t.visual_bg, t.bg),
        ("dialog_selected_bg on float_bg", sel, flt),
        ("dialog_selected_bg on block_bg", sel, t.block_bg()),
        ("tabline.active_bg on tabline.bg", tl.active_bg, tl.bg),
        ("tabline.hover_bg on tabline.bg", tl.hover_bg, tl.bg),
        ("float_border_fg on bg", t.float_border_fg, t.bg),
        ("chat_selected_bg on float_bg", chat_sel, flt),
        ("chat_selected_bg on bg", chat_sel, t.bg),
    ]
}

/// Regression: the cursor line and the selection once had almost the same
/// background, so a selection inside one line could not be seen.
#[test]
fn a_selected_state_differs_from_the_state_around_it() {
    let cat = UiTheme::catppuccin_mocha_transparent();
    let hc = opaque_high_contrast();
    for (name, t, least) in [
        ("catppuccin-mocha", &cat, STATE_CONTRAST),
        ("high-contrast", &hc, HC_STATE_CONTRAST),
    ] {
        let pairs = [("visual on cursorline", t.visual_bg, t.cursorline_bg)];
        assert_min_contrast(name, &pairs, least);
    }
    let cat_map = [("map selected", cat.map.selected_bg, cat.map.node_bg)];
    assert_min_contrast("catppuccin-mocha", &cat_map, STATE_CONTRAST);
    let hc_map = [("map selected", hc.map.selected_bg, hc.map.node_bg)];
    assert_min_contrast("high-contrast", &hc_map, WCAG_AA_NON_TEXT);
    let chat = [("chat selected", hc.chat_selected_bg(), hc.chat_panel_bg())];
    assert_min_contrast("high-contrast", &chat, HC_STATE_CONTRAST);
}

#[test]
fn catppuccin_mocha_flow_map_meets_wcag_aa_contrast() {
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
fn high_contrast_meets_wcag_aa_and_aaa_targets() {
    let t = opaque_high_contrast();
    let (tl, active) = (&t.tabline, t.tabline.active_bg);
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
        ("statusline_fg on bg", t.statusline_fg, t.statusline_bg),
        (
            "statusline_mode_fg on bg",
            t.statusline_mode_fg,
            t.statusline_mode_bg,
        ),
        ("tabline.active_fg on active", tl.active_fg, active),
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
        ("tabline.active_bg on tabline.bg", active, tl.bg),
    ];
    assert_min_contrast("high-contrast boundaries", &hc_boundaries, WCAG_HC_BOUNDARY);
}

#[test]
fn context_menu_meets_wcag_aa_contrast() {
    let themes = [
        (
            "catppuccin-mocha",
            UiTheme::catppuccin_mocha_transparent(),
            CATPPUCCIN_BASE,
        ),
        ("high-contrast", opaque_high_contrast(), HIGH_CONTRAST_BASE),
    ];
    for (name, t, base) in themes {
        let (bg, sel) = (t.block_bg(), t.dialog_selected_bg);
        let text = [
            ("float_title_fg on block_bg", t.float_title_fg, bg),
            ("float_fg on block_bg", t.float_fg, bg),
            ("float_fg on sel", t.float_fg, sel),
            ("dialog_key_fg on block_bg", t.dialog_key_fg, bg),
            ("dialog_key_fg on sel", t.dialog_key_fg, sel),
            ("block_muted_fg on block_bg", t.block_muted_fg(), bg),
        ];
        assert_min_contrast(name, &text, WCAG_AA_TEXT);
        let nontext = [
            ("block_bar_fg on block_bg", t.block_bar_fg(), bg),
            ("block_bar_fg on base", t.block_bar_fg(), base),
            ("float_border_fg on block_bg", t.float_border_fg, bg),
            ("float_border_fg on sel", t.float_border_fg, sel),
            ("float_border_fg on base", t.float_border_fg, base),
        ];
        assert_min_contrast(name, &nontext, WCAG_AA_NON_TEXT);
    }
}

#[test]
fn shared_block_overlays_meet_wcag_aa_contrast() {
    let themes = [
        (
            "catppuccin-mocha",
            UiTheme::catppuccin_mocha_transparent(),
            CATPPUCCIN_BASE,
            false,
        ),
        (
            "high-contrast",
            opaque_high_contrast(),
            HIGH_CONTRAST_BASE,
            true,
        ),
    ];
    for (name, t, base, require_sel_sep) in themes {
        let (bg, sel, flt) = (t.block_bg(), t.dialog_selected_bg, t.float_bg);
        let (muted, bar, matched) = (t.block_muted_fg(), t.block_bar_fg(), t.block_match_fg());
        let (sep, out) = (t.which_key_separator_fg, t.packages_outdated_fg);
        let text = [
            ("float_fg on block_bg", t.float_fg, bg),
            ("float_fg on sel", t.float_fg, sel),
            ("block_muted_fg on block_bg", muted, bg),
            ("block_muted_fg on sel", muted, sel),
            ("block_muted_fg on float_bg", muted, flt),
            ("block_match_fg on block_bg", matched, bg),
            ("block_match_fg on sel", matched, sel),
            ("dialog_key_fg on block_bg", t.dialog_key_fg, bg),
            ("dialog_key_fg on sel", t.dialog_key_fg, sel),
            ("which_key_group_fg on block_bg", t.which_key_group_fg, bg),
            ("which_key_desc_fg on block_bg", t.which_key_desc_fg, bg),
            ("which_key_separator_fg on block_bg", sep, bg),
            ("packages_ok_fg on block_bg", t.packages_ok_fg, bg),
            ("packages_ok_fg on sel", t.packages_ok_fg, sel),
            ("packages_outdated_fg on block_bg", out, bg),
            ("packages_outdated_fg on sel", out, sel),
            ("packages_failed_fg on block_bg", t.packages_failed_fg, bg),
            ("packages_failed_fg on sel", t.packages_failed_fg, sel),
            ("packages_busy_fg on block_bg", t.packages_busy_fg, bg),
            ("more_msg_fg on block_bg", t.more_msg_fg, bg),
            ("float_title_fg on float_bg", t.float_title_fg, flt),
            ("float_fg on float_bg", t.float_fg, flt),
            ("packages_ok_fg on float_bg", t.packages_ok_fg, flt),
            ("packages_outdated_fg on float_bg", out, flt),
            ("packages_failed_fg on float_bg", t.packages_failed_fg, flt),
        ];
        assert_min_contrast(name, &text, WCAG_AA_TEXT);
        let mut nontext = vec![
            ("block_bar_fg on block_bg", bar, bg),
            ("block_bar_fg on base", bar, base),
            ("float_border_fg on block_bg", t.float_border_fg, bg),
            ("float_border_fg on sel", t.float_border_fg, sel),
        ];
        if require_sel_sep {
            nontext.push(("dialog_selected_bg on block_bg", sel, bg));
            nontext.push(("dialog_selected_bg on float_bg", sel, flt));
        }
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
        let (fg, bg) = (t.inlay_hint_fg, t.inlay_hint_bg);
        let pairs = [("inlay_hint_fg on inlay_hint_bg", fg, bg)];
        assert_min_contrast(name, &pairs, WCAG_AA_TEXT);
    }
}
