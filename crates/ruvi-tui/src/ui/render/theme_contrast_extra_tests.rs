//! Contrast of the status message severity colors and the context menu.

use super::*;

#[test]
fn status_message_severity_colors_meet_wcag_contrast_in_builtin_themes() {
    let mut mocha = UiTheme::catppuccin_mocha_transparent();
    mocha.cmdline_bg = Color::Rgb(30, 30, 46); // Catppuccin Mocha Base #1E1E2E
    let hc = opaque_high_contrast();

    for (name, theme, min_ratio) in [
        ("catppuccin-mocha status messages", &mocha, WCAG_AA_TEXT),
        ("high-contrast status messages", &hc, WCAG_AAA_TEXT),
    ] {
        let pairs = [
            (
                "info (cmdline_fg on cmdline_bg)",
                theme.cmdline_fg,
                theme.cmdline_bg,
            ),
            (
                "warn (diagnostic_warn_fg on cmdline_bg)",
                theme.diagnostic_warn_fg,
                theme.cmdline_bg,
            ),
            (
                "error (diagnostic_error_fg on cmdline_bg)",
                theme.diagnostic_error_fg,
                theme.cmdline_bg,
            ),
            (
                "prompt (more_msg_fg on cmdline_bg)",
                theme.more_msg_fg,
                theme.cmdline_bg,
            ),
        ];
        assert_min_contrast(name, &pairs, min_ratio);
    }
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
        let text = [
            ("float_title_fg on float_bg", t.float_title_fg, t.float_bg),
            ("float_fg on float_bg", t.float_fg, t.float_bg),
            ("float_fg on sel", t.float_fg, t.dialog_selected_bg),
            ("dialog_key_fg on float_bg", t.dialog_key_fg, t.float_bg),
            (
                "dialog_key_fg on sel",
                t.dialog_key_fg,
                t.dialog_selected_bg,
            ),
        ];
        assert_min_contrast(name, &text, WCAG_AA_TEXT);
        let nontext = [
            ("float_border_fg on float_bg", t.float_border_fg, t.float_bg),
            (
                "float_border_fg on sel",
                t.float_border_fg,
                t.dialog_selected_bg,
            ),
            ("float_border_fg on base", t.float_border_fg, base),
            ("marker on sel", t.dialog_key_fg, t.dialog_selected_bg),
        ];
        assert_min_contrast(name, &nontext, WCAG_AA_NON_TEXT);
    }
}

#[test]
fn muted_text_meets_wcag_aa_contrast_in_catppuccin_mocha() {
    const BASE: Color = Color::Rgb(30, 30, 46);
    let theme = UiTheme::catppuccin_mocha_transparent();
    let muted = theme.plugin_fg(PluginRole::Muted);
    let pairs = [
        ("Muted on chat_selected_bg", muted, theme.chat_selected_bg()),
        ("Muted on chat_panel_bg", muted, theme.chat_panel_bg()),
        ("Muted on Base", muted, BASE),
        ("Muted on float_bg", muted, theme.float_bg),
    ];
    assert_min_contrast("catppuccin-mocha muted text", &pairs, WCAG_AA_TEXT);
}
