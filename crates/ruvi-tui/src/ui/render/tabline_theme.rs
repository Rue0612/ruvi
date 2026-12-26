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
            count_fg: Color::Rgb(137, 180, 250),              // Blue #89B4FA (Title)
            hidden_fg: Color::Rgb(137, 180, 250),             // Blue #89B4FA
            indicator_fg: Color::Rgb(137, 180, 250),          // Blue #89B4FA
            inactive_indicator_fg: Color::Rgb(108, 112, 134), // Overlay0 #6C7086
            hover_bg: Color::Rgb(49, 50, 68),                 // Surface0 #313244
            close_fg: Color::Rgb(205, 214, 244),              // Text #CDD6F4
            preview_fg: None,
        }
    }

    /// `preview_fg`, or else `active_fg` moved toward `active_bg` by up to
    /// 20%, as far as it stays readable on it (4.5:1).
    #[must_use]
    pub fn preview_gray(&self) -> Color {
        self.preview_fg.unwrap_or_else(|| {
            (1..=MOST_FADED_PERCENT)
                .rev()
                .filter_map(|percent| mix(self.active_fg, self.active_bg, percent))
                .find(|&gray| contrast(gray, self.active_bg) >= READABLE_CONTRAST)
                .unwrap_or(self.active_fg)
        })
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

/// WCAG 2.2 contrast ratio of two RGB colors, 1 for any other.
fn contrast(first: Color, second: Color) -> f64 {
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
    match (luminance(first), luminance(second)) {
        (Some(one), Some(other)) => (one.max(other) + 0.05) / (one.min(other) + 0.05),
        _ => 1.0,
    }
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
        theme.preview_fg = None;
        theme.active_bg = Color::Reset;
        assert_eq!(theme.preview_gray(), theme.active_fg);
    }
}
