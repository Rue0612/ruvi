//! How well one color reads on another.

use super::Color;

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
}
