//! The colors of a diagnostic's message drawn as a block.

use ruvi_core::diagnostics::DiagnosticSeverity;

use super::contrast::{LEAST_CONTRAST, contrast, readable_on};
use super::{Color, UiTheme, diagnostic_fg};

/// Whether a theme draws messages as blocks, and the fills it sets for them
/// (`diagnostic_*_block_bg` in theme files). One it leaves out is the
/// severity's own color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticBlocks {
    /// Messages are blocks, unless the user's options say otherwise
    /// (`diagnostic_blocks`).
    pub shown: bool,
    /// Errors (`diagnostic_error_block_bg`).
    pub error: Option<Color>,
    /// Warnings (`diagnostic_warn_block_bg`).
    pub warn: Option<Color>,
    /// Infos (`diagnostic_info_block_bg`).
    pub info: Option<Color>,
    /// Hints (`diagnostic_hint_block_bg`).
    pub hint: Option<Color>,
}

impl DiagnosticBlocks {
    /// Plain text, and no fill of its own for any severity.
    pub const UNSET: Self = Self {
        shown: false,
        error: None,
        warn: None,
        info: None,
        hint: None,
    };
}

impl UiTheme {
    /// Text and fill of the block of a message.
    #[must_use]
    pub fn diagnostic_block(&self, severity: DiagnosticSeverity) -> (Color, Color) {
        let set = match severity {
            DiagnosticSeverity::Error => self.diagnostic_blocks.error,
            DiagnosticSeverity::Warn => self.diagnostic_blocks.warn,
            DiagnosticSeverity::Info => self.diagnostic_blocks.info,
            DiagnosticSeverity::Hint => self.diagnostic_blocks.hint,
        };
        let fill = set.unwrap_or_else(|| diagnostic_fg(severity, self));
        let text = if matches!(fill, Color::Rgb(..)) {
            self.text_on(fill, LEAST_CONTRAST)
        } else {
            // The terminal's own background, as behind a message with no fill.
            diagnostic_fg(severity, self)
        };
        (text, fill)
    }

    /// The theme's color that reads best on `fill`: its text, its background
    /// or the text of the statusline's mode, which is on a fill too. When none
    /// has `least` contrast, that one moves toward black or white until it has.
    pub(in crate::ui::render) fn text_on(&self, fill: Color, least: f64) -> Color {
        let on_fill = |color: Color| contrast(color, fill).unwrap_or_default();
        let mut own = self.statusline_mode_fg;
        for color in [self.fg, self.bg] {
            if on_fill(color) > on_fill(own) {
                own = color;
            }
        }
        readable_on(own, fill, least)
    }

    /// The screen's background as the text on `fill`, or, where that doesn't
    /// read, the theme's color that reads best on it.
    #[must_use]
    pub fn background_on(&self, fill: Color) -> Color {
        if contrast(self.bg, fill).is_none_or(|found| found >= LEAST_CONTRAST) {
            self.bg
        } else {
            self.text_on(fill, LEAST_CONTRAST)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEVERITIES: [DiagnosticSeverity; 4] = [
        DiagnosticSeverity::Error,
        DiagnosticSeverity::Warn,
        DiagnosticSeverity::Info,
        DiagnosticSeverity::Hint,
    ];

    fn assert_reads((text, fill): (Color, Color)) {
        let found = contrast(text, fill).unwrap();
        assert!(found >= LEAST_CONTRAST, "{found} for {text:?} on {fill:?}");
    }

    #[test]
    fn blocks_of_the_built_in_themes_read_in_their_own_colors() {
        for theme in [
            UiTheme::catppuccin_mocha_transparent(),
            UiTheme::high_contrast_transparent(),
        ] {
            for severity in SEVERITIES {
                let (text, fill) = theme.diagnostic_block(severity);
                assert_eq!(fill, diagnostic_fg(severity, &theme));
                assert_eq!(text, theme.statusline_mode_fg);
                assert_reads((text, fill));
            }
        }
    }

    /// Light text goes on a dark fill and dark text on a light one.
    #[test]
    fn a_theme_sets_the_fill_and_the_text_follows() {
        let mut theme = UiTheme::default();
        let (wine, orange) = (Color::Rgb(180, 60, 69), Color::Rgb(254, 177, 0));
        theme.fg = Color::Rgb(241, 237, 226);
        theme.diagnostic_blocks.error = Some(wine);
        theme.diagnostic_blocks.warn = Some(orange);
        let error = theme.diagnostic_block(DiagnosticSeverity::Error);
        assert_eq!(error, (theme.fg, wine));
        let warn = theme.diagnostic_block(DiagnosticSeverity::Warn);
        assert_eq!(warn, (theme.statusline_mode_fg, orange));
    }

    /// No text color of this theme reads on its fills, whatever they are.
    #[test]
    fn text_reads_on_any_fill_when_the_themes_own_colors_do_not() {
        let gray = Color::Rgb(127, 127, 127);
        let mut theme = UiTheme::default();
        (theme.fg, theme.bg, theme.statusline_mode_fg) = (gray, Color::Reset, gray);
        for red in (0..=u8::MAX).step_by(15) {
            for green in (0..=u8::MAX).step_by(15) {
                theme.diagnostic_error_fg = Color::Rgb(red, green, 90);
                assert_reads(theme.diagnostic_block(DiagnosticSeverity::Error));
            }
        }
    }

    #[test]
    fn a_transparent_block_keeps_the_color_of_plain_text() {
        let mut theme = UiTheme::default();
        theme.diagnostic_blocks.hint = Some(Color::Reset);
        assert_eq!(
            theme.diagnostic_block(DiagnosticSeverity::Hint),
            (theme.diagnostic_hint_fg, Color::Reset)
        );
    }
}
