//! Colors as lightness and hue, in Oklab (Björn Ottosson, 2020), where a color
//! made darker still looks like the same color.

use super::Color;
use super::contrast::{LUMINANCE_CUT, to_linear};

/// Tries that find the most saturated color, each half as far as the one before.
const CHROMA_TRIES: u32 = 12;
/// How far outside of sRGB a channel may be: less than one step of a byte.
const TOLERANCE: f64 = 0.0005;

/// A color as `(lightness, a, b)`: how light it is, from 0 to 1, and which
/// color, the farther from 0 the more saturated.
#[derive(Clone, Copy, Debug)]
pub(super) struct Oklab {
    pub(super) lightness: f64,
    a: f64,
    b: f64,
}

impl Oklab {
    /// `None` when `color` is one of the terminal's own.
    pub(super) fn of(color: Color) -> Option<Self> {
        let Color::Rgb(red, green, blue) = color else {
            return None;
        };
        let rgb = [red, green, blue].map(to_linear);
        let cones = times(
            [
                [0.412_221_470_8, 0.536_332_536_3, 0.051_445_992_9],
                [0.211_903_498_2, 0.680_699_545_1, 0.107_396_956_6],
                [0.088_302_461_9, 0.281_718_837_6, 0.629_978_700_5],
            ],
            rgb,
        )
        .map(f64::cbrt);
        let [lightness, a, b] = times(
            [
                [0.210_454_255_3, 0.793_617_785_0, -0.004_072_046_8],
                [1.977_998_495_1, -2.428_592_205_0, 0.450_593_709_9],
                [0.025_904_037_1, 0.782_771_766_2, -0.808_675_766_0],
            ],
            cones,
        );
        Some(Self { lightness, a, b })
    }

    /// How saturated the color is.
    pub(super) fn chroma(self) -> f64 {
        self.a.hypot(self.b)
    }

    /// The same hue at another lightness, `saturation` times as saturated, or
    /// as much as a screen can show.
    pub(super) fn at(self, lightness: f64, saturation: f64) -> Color {
        let shade = |share: f64| Self {
            lightness,
            a: self.a * share,
            b: self.b * share,
        };
        let (mut shown, mut step) = (saturation, saturation);
        if !shade(shown).is_shown() {
            shown = 0.0;
            for _ in 0..CHROMA_TRIES {
                step /= 2.0;
                if shade(shown + step).is_shown() {
                    shown += step;
                }
            }
        }
        let [red, green, blue] = shade(shown).linear().map(to_byte);
        Color::Rgb(red, green, blue)
    }

    fn is_shown(self) -> bool {
        self.linear()
            .iter()
            .all(|channel| (-TOLERANCE..=1.0 + TOLERANCE).contains(channel))
    }

    /// Red, green and blue as amounts of light. Outside of 0 to 1 no screen
    /// shows them.
    fn linear(self) -> [f64; 3] {
        let cones = times(
            [
                [1.0, 0.396_337_777_4, 0.215_803_757_3],
                [1.0, -0.105_561_345_8, -0.063_854_172_8],
                [1.0, -0.089_484_177_5, -1.291_485_548_0],
            ],
            [self.lightness, self.a, self.b],
        )
        .map(|root| root.powi(3));
        times(
            [
                [4.076_741_662_1, -3.307_711_591_3, 0.230_969_929_2],
                [-1.268_438_004_6, 2.609_757_401_1, -0.341_319_396_5],
                [-0.004_196_086_3, -0.703_418_614_7, 1.707_614_701_0],
            ],
            cones,
        )
    }
}

fn times(rows: [[f64; 3]; 3], by: [f64; 3]) -> [f64; 3] {
    rows.map(|row| row.iter().zip(by).map(|(a, b)| a * b).sum())
}

/// The byte sRGB has for an amount of light.
fn to_byte(light: f64) -> u8 {
    let share = if light <= LUMINANCE_CUT / 12.92 {
        light * 12.92
    } else {
        1.055f64.mul_add(light.powf(1.0 / 2.4), -0.055)
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a byte"
    )]
    let byte = (share.clamp(0.0, 1.0) * f64::from(u8::MAX)).round() as u8;
    byte
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_at_its_own_lightness_is_itself() {
        for red in (0..=u8::MAX).step_by(51) {
            for green in (0..=u8::MAX).step_by(51) {
                for blue in (0..=u8::MAX).step_by(51) {
                    let color = Color::Rgb(red, green, blue);
                    let lab = Oklab::of(color).unwrap();
                    assert_eq!(lab.at(lab.lightness, 1.0), color);
                }
            }
        }
        assert!(Oklab::of(Color::Reset).is_none());
    }

    #[test]
    fn a_hue_that_is_too_saturated_for_the_screen_is_the_nearest_shown() {
        let blue = Oklab::of(Color::Rgb(0, 0, 255)).unwrap();
        for lightness in [0.2, 0.9] {
            let Color::Rgb(red, green, most) = blue.at(lightness, 1.5) else {
                panic!("a color");
            };
            assert!(most > green && most > red, "{red} {green} {most}");
        }
        assert_eq!(blue.at(1.0, 0.0), Color::Rgb(255, 255, 255));
    }
}
