//! Muted text that can still be read on the background it is on. How faint
//! a theme's muted color is depends on what is behind it, and a card's
//! background is nearer to it than the map's.

use crate::ui::PluginRole;
use crate::ui::grid::Color;
use crate::ui::render::UiTheme;
use crate::ui::render::mix;

/// The least contrast of text and its background (WCAG 2.2, level AA).
const LEAST_CONTRAST: f64 = 4.5;
/// How far each try goes from the muted color to the text's, in
/// thousandths.
const STEP: usize = 50;
const WHOLE: u16 = 1000;

/// The relative luminance of a color that is known, as WCAG defines it.
fn luminance(color: Color) -> Option<f64> {
    let Color::Rgb(red, green, blue) = color else {
        return None;
    };
    let linear = |channel: u8| {
        let share = f64::from(channel) / f64::from(u8::MAX);
        if share <= 0.04045 {
            share / 12.92
        } else {
            ((share + 0.055) / 1.055).powf(2.4)
        }
    };
    Some(0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue))
}

/// The contrast of two colors; `None` when one is the terminal's own.
pub(super) fn contrast(a: Color, b: Color) -> Option<f64> {
    let (a, b) = (luminance(a)?, luminance(b)?);
    Some((a.max(b) + 0.05) / (a.min(b) + 0.05))
}

/// The theme's muted color, nearer to its text's as far as it must be to be
/// read on `bg`. The terminal's own background isn't known, so there a card's
/// stands for it: that one is nearer to the text, so what reads on it reads
/// on the terminal's too.
pub(super) fn muted_on(bg: Color, theme: &UiTheme) -> Color {
    let muted = theme.plugin_fg(PluginRole::Muted);
    let known = luminance(bg).is_some();
    let bg = if known { bg } else { theme.map.node_bg };
    let nearer = (0..=WHOLE)
        .step_by(STEP)
        .map(|share| mix(muted, theme.fg, share));
    let reads = |color: &Color| contrast(*color, bg).is_none_or(|found| found >= LEAST_CONTRAST);
    let mut nearer = nearer.filter(reads);
    nearer.next().unwrap_or(muted)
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
            let found = contrast(muted_on(bg, &theme), bg).unwrap();
            assert!(found >= LEAST_CONTRAST, "{found} on {bg:?}");
        }
        assert_eq!(theme.bg, Color::Reset);
        assert_eq!(
            muted_on(theme.bg, &theme),
            muted_on(theme.map.node_bg, &theme)
        );
    }
}
