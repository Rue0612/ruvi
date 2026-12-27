//! Tabline colors, kept apart from [`super::UiTheme`] so each part of the
//! theme stays small.

use super::Color;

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
    /// Tabline window-count color (Neovim's `Title`).
    pub count_fg: Color,
    /// Color of the count of tabs hidden past each end of the row, on `fill_bg`.
    pub hidden_fg: Color,
    /// Color of the mark (`┃`) before the current tab's label.
    pub indicator_fg: Color,
    /// Color of the mark (`┃`) before every other tab's label.
    pub inactive_indicator_fg: Color,
    /// Background of a tab under the mouse that is not the current tab.
    pub hover_bg: Color,
    /// Color of a tab's close icon.
    pub close_fg: Color,
    /// Gray of the current tab's mark when it is the preview tab. `None`
    /// takes it from the current tab's colors ([`Self::preview_gray`]).
    pub preview_fg: Option<Color>,
}

impl TablineTheme {
    /// The Catppuccin Mocha tabline colors.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            fg: Color::Rgb(127, 132, 156),                    // Overlay1 #7F849C
            bg: Color::Rgb(24, 24, 37),                       // Mantle #181825
            active_fg: Color::Rgb(205, 214, 244),             // Text #CDD6F4
            active_bg: Color::Rgb(69, 71, 90),                // Surface1 #45475A
            fill_bg: Color::Rgb(17, 17, 27),                  // Crust #11111B
            count_fg: Color::Rgb(180, 190, 254),              // Lavender #B4BEFE (Title)
            hidden_fg: Color::Rgb(137, 180, 250),             // Blue #89B4FA
            indicator_fg: Color::Rgb(137, 180, 250),          // Blue #89B4FA
            inactive_indicator_fg: Color::Rgb(127, 132, 156), // Overlay1 #7F849C
            hover_bg: Color::Rgb(49, 50, 68),                 // Surface0 #313244
            close_fg: Color::Rgb(205, 214, 244),              // Text #CDD6F4
            preview_fg: None,
        }
    }

    /// Foreground for a hovered tab: `active_fg` when it reaches 4.5:1 on
    /// `hover_bg` (or when contrast cannot be computed), otherwise `fg` when
    /// `fg` has higher contrast on `hover_bg`.
    #[must_use]
    pub fn hover_fg(&self) -> Color {
        match rgb_contrast(self.active_fg, self.hover_bg) {
            Some(active_ratio) if active_ratio < READABLE_CONTRAST => {
                if rgb_contrast(self.fg, self.hover_bg)
                    .is_some_and(|fg_ratio| fg_ratio > active_ratio)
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
        match rgb_contrast(preferred, bg) {
            Some(ratio) if ratio < READABLE_CONTRAST => fallback,
            _ => preferred,
        }
    }

    /// `preview_fg` on `active_bg`, or else `fg` moved toward `bg` by up to
    /// 20%, as far as it stays readable on `bg` (4.5:1).
    #[must_use]
    pub fn preview_gray_for(&self, fg: Color, bg: Color) -> Color {
        if bg == self.active_bg
            && let Some(explicit) = self.preview_fg
        {
            return explicit;
        }
        (1..=MOST_FADED_PERCENT)
            .rev()
            .filter_map(|percent| mix(fg, bg, percent))
            .find(|&gray| contrast(gray, bg) >= READABLE_CONTRAST)
            .unwrap_or(fg)
    }

    /// `preview_fg`, or else `active_fg` moved toward `active_bg` by up to
    /// 20%, as far as it stays readable on it (4.5:1).
    #[must_use]
    pub fn preview_gray(&self) -> Color {
        self.preview_gray_for(self.active_fg, self.active_bg)
    }
}

/// How far the gray goes from the text color to the background, at most.
const MOST_FADED_PERCENT: u16 = 20;
/// Least contrast of the gray on its background (WCAG 2.2 AA for text).
const READABLE_CONTRAST: f64 = 4.5;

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

/// WCAG 2.2 contrast ratio of two RGB colors, `None` if either is non-RGB.
fn rgb_contrast(first: Color, second: Color) -> Option<f64> {
    let luminance = |color| {
        let Color::Rgb(red, green, blue) = color else {
            return None;
        };
        let linear = |channel: u8| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        Some(0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue))
    };
    let (one, other) = (luminance(first)?, luminance(second)?);
    Some((one.max(other) + 0.05) / (one.min(other) + 0.05))
}

/// WCAG 2.2 contrast ratio of two RGB colors, 1 for any other.
fn contrast(first: Color, second: Color) -> f64 {
    rgb_contrast(first, second).unwrap_or(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gray_is_faded_text_that_stays_readable() {
        let theme = TablineTheme::catppuccin_mocha();
        let gray = theme.preview_gray();
        assert_ne!(gray, theme.active_fg);
        assert!(contrast(gray, theme.active_bg) >= READABLE_CONTRAST);
    }

    #[test]
    fn a_theme_can_set_the_gray_and_non_rgb_colors_are_kept() {
        let mut theme = TablineTheme::catppuccin_mocha();
        theme.preview_fg = Some(Color::Rgb(1, 2, 3));
        assert_eq!(theme.preview_gray(), Color::Rgb(1, 2, 3));
        // Explicit preview_fg applies only on active_bg, not hover_bg.
        assert_eq!(
            theme.preview_gray_for(theme.hover_fg(), theme.hover_bg),
            Color::Rgb(0xAE, 0xB5, 0xD1)
        );
        theme.preview_fg = None;
        theme.active_bg = Color::Reset;
        assert_eq!(theme.preview_gray(), theme.active_fg);
    }

    #[test]
    fn state_aware_helpers_fall_back_for_high_contrast_and_keep_non_rgb() {
        let hc = TablineTheme::high_contrast();
        assert_eq!(hc.hover_fg(), hc.fg);
        assert_eq!(
            TablineTheme::readable_fg(hc.count_fg, hc.active_fg, hc.active_bg),
            hc.count_fg
        );
        assert_eq!(
            TablineTheme::readable_fg(hc.count_fg, hc.hover_fg(), hc.hover_bg),
            hc.fg
        );
        assert_eq!(TablineTheme::readable_fg(hc.count_fg, hc.fg, hc.bg), hc.fg);
        assert_eq!(
            hc.preview_gray_for(hc.hover_fg(), hc.hover_bg),
            Color::Rgb(0xDD, 0xDE, 0xE2)
        );

        // Non-RGB backgrounds or foregrounds preserve the preferred color.
        let mut non_rgb = hc;
        non_rgb.hover_bg = Color::Reset;
        assert_eq!(non_rgb.hover_fg(), non_rgb.active_fg);
        assert_eq!(
            TablineTheme::readable_fg(hc.count_fg, hc.fg, Color::Reset),
            hc.count_fg
        );
        assert_eq!(
            TablineTheme::readable_fg(Color::Reset, hc.fg, hc.bg),
            Color::Reset
        );
    }
}
