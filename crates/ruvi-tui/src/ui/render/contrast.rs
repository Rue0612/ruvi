//! How well one color reads on another.

use super::{Color, PluginRole, UiTheme, mix};

/// The least contrast of text and its background (WCAG 2.2, level AA).
pub(crate) const LEAST_CONTRAST: f64 = 4.5;

/// Up to this share of a byte, sRGB is a straight line.
pub(super) const LUMINANCE_CUT: f64 = 0.04045;

/// The amount of light, from 0 to 1, of a channel of an sRGB color.
pub(super) fn to_linear(channel: u8) -> f64 {
    let share = f64::from(channel) / f64::from(u8::MAX);
    if share <= LUMINANCE_CUT {
        share / 12.92
    } else {
        ((share + 0.055) / 1.055).powf(2.4)
    }
}

/// The relative luminance of a color that is known, as WCAG defines it.
fn luminance(color: Color) -> Option<f64> {
    let Color::Rgb(red, green, blue) = color else {
        return None;
    };
    Some(0.2126 * to_linear(red) + 0.7152 * to_linear(green) + 0.0722 * to_linear(blue))
}

/// The two ends a color is moved toward until it reads.
const DARKEST: Color = Color::Rgb(u8::MIN, u8::MIN, u8::MIN);
const LIGHTEST: Color = Color::Rgb(u8::MAX, u8::MAX, u8::MAX);
/// How far each try goes toward an end, in thousandths.
const STEP: usize = 50;
const WHOLE: u16 = 1000;

/// `color`, moved toward black or white, whichever reads better on `bg`, as
/// far as it must be to have `least` contrast. It keeps its hue unless it
/// has to go all the way, as the terminal's own color does. Nothing moves
/// when `bg` is the terminal's own.
pub(crate) fn readable_on(color: Color, bg: Color, least: f64) -> Color {
    let on_bg = |color: Color| contrast(color, bg);
    if on_bg(DARKEST).is_none() {
        return color;
    }
    let end = if on_bg(DARKEST) > on_bg(LIGHTEST) {
        DARKEST
    } else {
        LIGHTEST
    };
    (0..=WHOLE)
        .step_by(STEP)
        .map(|share| mix(color, end, share))
        .find(|&color| on_bg(color).is_some_and(|found| found >= least))
        .unwrap_or(end)
}

impl UiTheme {
    /// `color`, nearer to the theme's text as far as it must be to be read on
    /// `bg`. The terminal's own background isn't known, so there a card's
    /// stands for it: that one is nearer to the text, so what reads on it
    /// reads on the terminal's too.
    #[must_use]
    pub fn readable(&self, color: Color, bg: Color) -> Color {
        let known = matches!(bg, Color::Rgb(..));
        let bg = if known { bg } else { self.map.node_bg };
        let reads = |color: &Color| contrast(*color, bg).is_none_or(|it| it >= LEAST_CONTRAST);
        (0..=WHOLE)
            .step_by(STEP)
            .map(|share| mix(color, self.fg, share))
            .find(reads)
            .unwrap_or(color)
    }

    /// The theme's muted color on `bg`, as [`Self::readable`] has it: how
    /// faint it is depends on what is behind it.
    #[must_use]
    pub fn muted_on(&self, bg: Color) -> Color {
        self.readable(self.plugin_fg(PluginRole::Muted), bg)
    }
}

/// The contrast of two colors; `None` when one is the terminal's own.
pub(crate) fn contrast(a: Color, b: Color) -> Option<f64> {
    let (a, b) = (luminance(a)?, luminance(b)?);
    Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_is_the_one_of_wcag() {
        let (black, white) = (Color::Rgb(0, 0, 0), Color::Rgb(255, 255, 255));
        assert!((contrast(black, white).unwrap() - 21.0).abs() < 0.01);
        assert!((contrast(white, white).unwrap() - 1.0).abs() < 0.01);
        assert_eq!(contrast(Color::Reset, white), None);
    }

    #[test]
    fn muted_text_reads_on_every_background_of_a_map() {
        let theme = UiTheme::default();
        for bg in [theme.map.node_bg, theme.map.selected_bg] {
            let found = contrast(theme.muted_on(bg), bg).unwrap();
            assert!(found >= LEAST_CONTRAST, "{found} on {bg:?}");
        }
        assert_eq!(theme.bg, Color::Reset);
        assert_eq!(theme.muted_on(theme.bg), theme.muted_on(theme.map.node_bg));
    }

    #[test]
    fn a_color_moves_only_as_far_as_it_must_to_be_read() {
        let (pink, sand) = (Color::Rgb(226, 133, 254), Color::Rgb(174, 167, 152));
        let night = Color::Rgb(21, 21, 21);
        assert_eq!(readable_on(pink, night, LEAST_CONTRAST), pink);
        assert_eq!(
            readable_on(pink, sand, LEAST_CONTRAST),
            Color::Rgb(79, 46, 88)
        );
        assert!(contrast(readable_on(pink, sand, LEAST_CONTRAST), sand).unwrap() >= LEAST_CONTRAST);
        assert_eq!(readable_on(pink, Color::Reset, LEAST_CONTRAST), pink);
        assert_eq!(readable_on(Color::Reset, sand, LEAST_CONTRAST), DARKEST);
    }
}
