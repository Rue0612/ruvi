//! Contrast of the status message severity colors.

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
