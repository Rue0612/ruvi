//! The colors of what a search found (decision 0126).

use super::contrast::contrast;
use super::oklab::Oklab;
use super::{CellModifiers, Color, UiTheme};

/// The least contrast of a letter that keeps the color of its code (WCAG 2.2,
/// level AAA): several colors on one bright block are harder to read than one.
const LETTER_CONTRAST: f64 = 7.0;
/// How much more saturated such a letter may be. Without it a dark color
/// looks gray beside its code.
const MORE_SATURATED: f64 = 1.5;
/// Below this chroma a color is a gray, and stays one.
const LEAST_CHROMA: f64 = 0.04;
/// Tries that find the lightness of a letter, each half as far as the one before.
const LIGHTNESS_TRIES: u32 = 10;

/// Gives matches their colors. Keep one while drawing: it remembers the
/// letters it worked out, and code has few colors.
pub(crate) struct MatchColors<'a> {
    pub(crate) theme: &'a UiTheme,
    /// Color of the code, block, and the letter for the two.
    known: Vec<(Color, Color, Color)>,
}

impl<'a> MatchColors<'a> {
    pub(crate) const fn new(theme: &'a UiTheme) -> Self {
        let known = Vec::new();
        Self { theme, known }
    }

    /// Text, background and marks of a match, the `current` one or another,
    /// over text of color `code`.
    pub(crate) fn of(&mut self, current: bool, code: Color) -> (Color, Color, CellModifiers) {
        let theme = self.theme;
        let (text, block, marks) = if current {
            let marks = CellModifiers::MARKED | CellModifiers::MARKED_SUBTLE;
            (theme.cursearch_fg, theme.cursearch_bg, marks)
        } else {
            (
                theme.search_fg,
                theme.search_bg,
                CellModifiers::MARKED_SUBTLE,
            )
        };
        text.map_or_else(
            || (self.letter(code, block), block, marks | CellModifiers::BOLD),
            |text| (text, block, marks),
        )
    }

    fn letter(&mut self, code: Color, block: Color) -> Color {
        let same = |(from, on, _): &&(Color, Color, Color)| (*from, *on) == (code, block);
        if let Some((_, _, letter)) = self.known.iter().find(same) {
            return *letter;
        }
        let letter = self.theme.letter_on(code, block);
        self.known.push((code, block, letter));
        letter
    }
}

impl UiTheme {
    /// `code`, darker or lighter until it reads on `block`. The normal text
    /// color has no hue to keep, so it gives way to the theme's color that
    /// reads best.
    pub(in crate::ui) fn letter_on(&self, code: Color, block: Color) -> Color {
        let on_block = |color: Color| contrast(color, block).unwrap_or_default();
        let (Color::Rgb(..), true) = (block, code != self.fg) else {
            return self.plain_letter_on(code, block);
        };
        let Some(lab) = Oklab::of(code) else {
            return self.plain_letter_on(code, block);
        };
        if on_block(code) >= LETTER_CONTRAST {
            return code;
        }
        let saturation = if lab.chroma() > LEAST_CHROMA {
            MORE_SATURATED
        } else {
            1.0
        };
        let (black, white) = (lab.at(0.0, 0.0), lab.at(1.0, 0.0));
        let (end, mut letter) = if on_block(black) > on_block(white) {
            (0.0, black)
        } else {
            (1.0, white)
        };
        // Halfway to the end and back, as near to the code's own as it reads.
        let (mut reads, mut own) = (end, lab.lightness);
        for _ in 0..LIGHTNESS_TRIES {
            let middle = f64::midpoint(reads, own);
            let tried = lab.at(middle, saturation);
            if on_block(tried) >= LETTER_CONTRAST {
                (reads, letter) = (middle, tried);
            } else {
                own = middle;
            }
        }
        letter
    }

    fn plain_letter_on(&self, code: Color, block: Color) -> Color {
        if matches!(block, Color::Rgb(..)) {
            self.text_on(block, LETTER_CONTRAST)
        } else {
            code
        }
    }
}

#[cfg(test)]
#[path = "match_colors_tests.rs"]
mod tests;
