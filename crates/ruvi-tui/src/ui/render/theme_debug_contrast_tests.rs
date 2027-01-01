//! WCAG 2.2 AA contrast checks for [`DebugTheme`] surfaces and tokens.

use super::*;

const CATPPUCCIN_BASE: Color = Color::Rgb(30, 30, 46); // Base #1E1E2E

fn opaque_catppuccin_mocha() -> UiTheme {
    let mut theme = UiTheme::catppuccin_mocha_transparent();
    theme.bg = CATPPUCCIN_BASE;
    theme.cmdline_bg = CATPPUCCIN_BASE;
    theme
}

pub(super) fn audited_debug_text_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    let d = &theme.debug;
    let (bg, cl, vis, fb, cmd) = (
        theme.bg,
        theme.cursorline_bg,
        theme.visual_bg,
        theme.float_bg,
        theme.cmdline_bg,
    );
    let (badge_fg, badge_bg) = theme.debug_badge_colors();
    vec![
        ("debug.faint on bg", d.faint, bg),
        ("debug.faint on cursorline_bg", d.faint, cl),
        ("debug.faint on visual_bg", d.faint, vis),
        ("debug.faint on float_bg", d.faint, fb),
        ("debug.faint on cmdline_bg", d.faint, cmd),
        ("debug.breakpoint on bg", d.breakpoint, bg),
        ("debug.breakpoint on cursorline_bg", d.breakpoint, cl),
        ("debug.breakpoint on visual_bg", d.breakpoint, vis),
        ("debug.breakpoint on float_bg", d.breakpoint, fb),
        ("debug.condition on bg", d.condition, bg),
        ("debug.condition on cursorline_bg", d.condition, cl),
        ("debug.condition on visual_bg", d.condition, vis),
        ("debug.condition on float_bg", d.condition, fb),
        ("debug.log on bg", d.log, bg),
        ("debug.log on cursorline_bg", d.log, cl),
        ("debug.log on visual_bg", d.log, vis),
        ("debug.log on float_bg", d.log, fb),
        ("debug.value on bg", d.value, bg),
        ("debug.value on cursorline_bg", d.value, cl),
        ("debug.value on visual_bg", d.value, vis),
        ("debug.value on float_bg", d.value, fb),
        ("debug.changed on bg", d.changed, bg),
        ("debug.changed on cursorline_bg", d.changed, cl),
        ("debug.changed on visual_bg", d.changed, vis),
        ("debug.changed on float_bg", d.changed, fb),
        ("debug.stopped_fg on bg", d.stopped_fg, bg),
        (
            "debug.stopped_fg on debug.stopped_bg",
            d.stopped_fg,
            d.stopped_bg,
        ),
        (
            "debug.stopped_fg on statusline_bg",
            d.stopped_fg,
            theme.statusline_bg,
        ),
        ("fg on debug.stopped_bg", theme.fg, d.stopped_bg),
        (
            "diagnostic_error_fg on debug.stopped_bg",
            theme.diagnostic_error_fg,
            d.stopped_bg,
        ),
        ("debug_badge_fg on debug_badge_bg", badge_fg, badge_bg),
    ]
}

pub(super) fn audited_debug_nontext_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
    vec![("debug.stopped_bg on bg", theme.debug.stopped_bg, theme.bg)]
}

fn audited_debug_stopped_syntax_pairs(theme: &UiTheme) -> Vec<(&'static str, Color, Color)> {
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
    groups
        .into_iter()
        .map(|group| {
            let fg = theme
                .syntax
                .get(group)
                .and_then(|st| st.fg)
                .unwrap_or(theme.fg);
            ("syntax on debug.stopped_bg", fg, theme.debug.stopped_bg)
        })
        .collect()
}

#[test]
fn debug_theme_meets_wcag_aa_contrast() {
    let catppuccin = opaque_catppuccin_mocha();
    assert_min_contrast(
        "catppuccin-mocha debug text",
        &audited_debug_text_pairs(&catppuccin),
        WCAG_AA_TEXT,
    );

    let hc = opaque_high_contrast();
    assert_min_contrast(
        "high-contrast debug text",
        &audited_debug_text_pairs(&hc),
        WCAG_AA_TEXT,
    );
    assert_min_contrast(
        "high-contrast debug non-text",
        &audited_debug_nontext_pairs(&hc),
        WCAG_AA_NON_TEXT,
    );
    assert_min_contrast(
        "high-contrast syntax on debug.stopped_bg",
        &audited_debug_stopped_syntax_pairs(&hc),
        WCAG_AA_TEXT,
    );

    let mut light = opaque_catppuccin_mocha();
    light.bg = Color::Rgb(255, 255, 255);
    light.fg = Color::Rgb(21, 21, 21);
    light.statusline_mode_fg = Color::Rgb(21, 21, 21);
    light.debug.log = Color::Rgb(21, 21, 21);
    let (badge_fg, badge_bg) = light.debug_badge_colors();
    assert_min_contrast(
        "light debug badge",
        &[("debug_badge_fg on debug_badge_bg", badge_fg, badge_bg)],
        WCAG_AA_TEXT,
    );
}
