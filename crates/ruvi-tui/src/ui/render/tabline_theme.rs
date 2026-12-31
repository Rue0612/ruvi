//! Tabline colors, kept apart from [`super::UiTheme`] so each part of the
//! theme stays small.

use super::Color;
use super::contrast::{LEAST_CONTRAST, contrast};

/// Colors of the tabline (Neovim's `TabLine`, `TabLineSel` and `TabLineFill`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TablineTheme {
    /// Inactive tabline text foreground color.
    pub fg: Color,
    /// Inactive tabline background color (`Color::Reset` preserves terminal transparency).
    pub bg: Color,
    /// Active tabline tab foreground color.
    pub active_fg: Color,
    /// Active tabline tab background color.
    pub active_bg: Color,
    /// Tabline background between and after the tabs (`Color::Reset` keeps
    /// transparency).
    pub fill_bg: Color,
    /// Color of the count of tabs hidden past each end of the row, on `fill_bg`.
    pub hidden_fg: Color,
    /// Background of a tab under the mouse that is not the current tab.
    pub hover_bg: Color,
    /// Color of a tab's close icon.
    pub close_fg: Color,
    /// Text of a tab under the mouse that is not the current tab. `None` is
    /// `active_fg`.
    pub hover_fg: Option<Color>,
    /// Color of the word `preview` on the current tab. `None` takes it from
    /// the current tab's colors ([`Self::preview_gray`]).
    pub preview_fg: Option<Color>,
}

impl TablineTheme {
    /// The Catppuccin Mocha tabline colors.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            fg: Color::Rgb(127, 132, 156),        // Overlay1 #7F849C
            bg: Color::Rgb(24, 24, 37),           // Mantle #181825
            active_fg: Color::Rgb(205, 214, 244), // Text #CDD6F4
            active_bg: Color::Rgb(69, 71, 90),    // Surface1 #45475A
            fill_bg: Color::Rgb(17, 17, 27),      // Crust #11111B
            hidden_fg: Color::Rgb(137, 180, 250), // Blue #89B4FA
            hover_bg: Color::Rgb(49, 50, 68),     // Surface0 #313244
            close_fg: Color::Rgb(205, 214, 244),  // Text #CDD6F4
            hover_fg: None,
            preview_fg: None,
        }
    }

    /// Text of a tab under the mouse that is not the current tab: explicit
    /// `hover_fg`, or else `active_fg` when it reaches 4.5:1 on `hover_bg` (or
    /// when contrast cannot be computed), falling back to `fg` when `fg` has
    /// higher contrast on `hover_bg`.
    #[must_use]
    pub fn hover_text(&self) -> Color {
        if let Some(explicit) = self.hover_fg {
            return explicit;
        }
        match contrast(self.active_fg, self.hover_bg) {
            Some(active_ratio) if active_ratio < LEAST_CONTRAST => {
                if contrast(self.fg, self.hover_bg).is_some_and(|fg_ratio| fg_ratio > active_ratio)
                {
                    self.fg
                } else {
                    self.active_fg
                }
            }
            _ => self.active_fg,
        }
    }

    /// Returns `preferred` when it reaches 4.5:1 on `bg` (or when either color
    /// is non-RGB), and falls back to `fallback` otherwise.
    #[must_use]
    pub fn readable_fg(preferred: Color, fallback: Color, bg: Color) -> Color {
        match contrast(preferred, bg) {
            Some(ratio) if ratio < LEAST_CONTRAST => fallback,
            _ => preferred,
        }
    }

    /// Color of the word `preview` on the current tab: `preview_fg`, or else a
    /// quieter `active_fg`.
    #[must_use]
    pub fn preview_gray(&self) -> Color {
        self.preview_fg
            .unwrap_or_else(|| faded(self.active_fg, self.active_bg))
    }

    /// Color of the dotted stripe beside a tab that is set apart, with the
    /// background `block` and the text `name`: the first of the two that reads
    /// on the bar, or else the quiet color of the other tabs' names.
    #[must_use]
    pub fn dots(&self, block: Color, name: Color) -> Color {
        [block, name]
            .into_iter()
            .find(|&color| {
                contrast(color, self.fill_bg).is_some_and(|found| found >= LEAST_CONTRAST)
            })
            .unwrap_or(self.fg)
    }

    /// Color of the word `preview` on a tab under the mouse.
    #[must_use]
    pub fn hover_preview_gray(&self) -> Color {
        faded(self.hover_text(), self.hover_bg)
    }
}

/// How far a quieter text goes from its color to the background, at most.
const MOST_FADED_PERCENT: u16 = 20;

/// `text` moved toward `bg` by up to [`MOST_FADED_PERCENT`], as far as it
/// stays readable on it (4.5:1).
fn faded(text: Color, bg: Color) -> Color {
    (1..=MOST_FADED_PERCENT)
        .rev()
        .filter_map(|percent| mix(text, bg, percent))
        .find(|&gray| contrast(gray, bg).is_some_and(|found| found >= LEAST_CONTRAST))
        .unwrap_or(text)
}

/// `from` moved `percent` of the way to `to`. `None` unless both are RGB.
fn mix(from: Color, to: Color, percent: u16) -> Option<Color> {
    let (Color::Rgb(red, green, blue), Color::Rgb(to_red, to_green, to_blue)) = (from, to) else {
        return None;
    };
    let channel = |from: u8, to: u8| {
        let mixed = (u16::from(from) * (100 - percent) + u16::from(to) * percent + 50) / 100;
        u8::try_from(mixed).unwrap_or(u8::MAX)
    };
    Some(Color::Rgb(
        channel(red, to_red),
        channel(green, to_green),
        channel(blue, to_blue),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gray_is_faded_text_that_stays_readable() {
        for theme in [
            TablineTheme::catppuccin_mocha(),
            TablineTheme::high_contrast(),
        ] {
            let (current, hover) = (theme.preview_gray(), theme.hover_preview_gray());
            assert_ne!(current, theme.active_fg);
            assert!(contrast(current, theme.active_bg).unwrap() >= LEAST_CONTRAST);
            assert_ne!(hover, theme.hover_text());
            assert!(contrast(hover, theme.hover_bg).unwrap() >= LEAST_CONTRAST);
        }
    }

    #[test]
    fn the_dots_take_the_first_color_that_reads_on_the_bar() {
        let (light, dark) = (Color::Rgb(240, 240, 240), Color::Rgb(40, 40, 40));
        let mut theme = TablineTheme::catppuccin_mocha();
        assert_eq!(theme.dots(light, dark), light);
        assert_eq!(theme.dots(dark, light), light);
        assert_eq!(theme.dots(dark, dark), theme.fg);
        theme.fill_bg = Color::Reset;
        assert_eq!(theme.dots(light, dark), theme.fg, "an unknown bar");
    }

    #[test]
    fn a_theme_can_set_the_gray_and_non_rgb_colors_are_kept() {
        let mut theme = TablineTheme::catppuccin_mocha();
        theme.preview_fg = Some(Color::Rgb(1, 2, 3));
        assert_eq!(theme.preview_gray(), Color::Rgb(1, 2, 3));
        // Explicit preview_fg applies only on active_bg, not hover_bg.
        assert_eq!(theme.hover_preview_gray(), Color::Rgb(0xAE, 0xB5, 0xD1));
        theme.preview_fg = None;
        theme.active_bg = Color::Reset;
        assert_eq!(theme.preview_gray(), theme.active_fg);
    }

    #[test]
    fn state_aware_helpers_fall_back_for_high_contrast_and_keep_non_rgb() {
        let hc = TablineTheme::high_contrast();
        assert_eq!(hc.hover_text(), hc.fg);
        let mut hc_no_hover_fg = hc;
        hc_no_hover_fg.hover_fg = None;
        assert_eq!(hc_no_hover_fg.hover_text(), hc.fg);

        assert_eq!(
            TablineTheme::readable_fg(hc.close_fg, hc.active_fg, hc.active_bg),
            hc.close_fg
        );
        assert_eq!(
            TablineTheme::readable_fg(hc.close_fg, hc.hover_text(), hc.hover_bg),
            hc.fg
        );
        assert_eq!(TablineTheme::readable_fg(hc.close_fg, hc.fg, hc.bg), hc.fg);
        assert_eq!(hc.hover_preview_gray(), Color::Rgb(0xDD, 0xDE, 0xE2));

        // Non-RGB backgrounds or foregrounds preserve the preferred color.
        let mut non_rgb = hc_no_hover_fg;
        non_rgb.hover_bg = Color::Reset;
        assert_eq!(non_rgb.hover_text(), non_rgb.active_fg);
        assert_eq!(
            TablineTheme::readable_fg(hc.close_fg, hc.fg, Color::Reset),
            hc.close_fg
        );
        assert_eq!(
            TablineTheme::readable_fg(Color::Reset, hc.fg, hc.bg),
            Color::Reset
        );
    }
}
