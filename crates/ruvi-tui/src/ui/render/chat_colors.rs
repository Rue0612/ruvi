//! Colors of the harness chat's panels (decision 0032): the theme sets both
//! `transcript_*` keys or neither, and with neither ruvi mixes them from the
//! theme's float background and text (decision 0033).

use super::{Color, UiTheme};

/// How far a panel's background moves from `float_bg` toward `fg`, in
/// thousandths.
pub const PANEL_MIX_PERMILLE: u16 = 50;
/// How far the selected block's background moves, in thousandths.
pub const SELECTED_MIX_PERMILLE: u16 = 120;
const PERMILLE: u16 = 1000;

/// The chat colors a theme sets; `None` means derived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChatColors {
    /// `transcript_panel_bg`: a panel's background (your message, a review).
    pub panel_bg: Option<Color>,
    /// `transcript_selected_bg`: the selected block's background.
    pub selected_bg: Option<Color>,
}

impl ChatColors {
    /// Neither color set.
    pub const UNSET: Self = Self {
        panel_bg: None,
        selected_bg: None,
    };
}

/// `a` moved `permille` thousandths toward `b`; `a` itself when either is
/// not an RGB color.
#[must_use]
pub const fn mix(a: Color, b: Color, permille: u16) -> Color {
    const fn channel(a: u8, b: u8, permille: u16) -> u8 {
        let (a, b, p, whole) = (a as u32, b as u32, permille as u32, PERMILLE as u32);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a weighted mean of two bytes is a byte"
        )]
        let mixed = ((a * (whole - p) + b * p) / whole) as u8;
        mixed
    }
    match (a, b) {
        (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) => Color::Rgb(
            channel(ar, br, permille),
            channel(ag, bg, permille),
            channel(ab, bb, permille),
        ),
        _ => a,
    }
}

impl UiTheme {
    /// A block's background: `float_bg` moved toward the text, so that the
    /// block stands out from the text behind it without a border.
    #[must_use]
    pub const fn block_bg(&self) -> Color {
        mix(self.float_bg, self.fg, SELECTED_MIX_PERMILLE)
    }

    /// Secondary text on a block's surfaces (`block_bg()`, `dialog_selected_bg`,
    /// and `float_bg`), calibrated for WCAG AA text contrast (>= 4.5:1).
    #[must_use]
    pub const fn block_muted_fg(&self) -> Color {
        self.statusline_devinfo_fg
    }

    /// Default left bar and divider color on `block_bg()`, calibrated for
    /// WCAG AA non-text contrast (>= 3.0:1).
    #[must_use]
    pub const fn block_bar_fg(&self) -> Color {
        self.indent_scope_fg
    }

    /// Fuzzy match highlight foreground on `block_bg()` and `dialog_selected_bg`,
    /// calibrated for WCAG AA text contrast (>= 4.5:1).
    #[must_use]
    pub const fn block_match_fg(&self) -> Color {
        self.diagnostic_info_fg
    }

    /// A chat panel's background: `transcript_panel_bg`, or mixed.
    #[must_use]
    pub const fn chat_panel_bg(&self) -> Color {
        match self.transcript.panel_bg {
            Some(color) => color,
            None => mix(self.float_bg, self.fg, PANEL_MIX_PERMILLE),
        }
    }

    /// The selected block's background: `transcript_selected_bg`, or mixed.
    #[must_use]
    pub const fn chat_selected_bg(&self) -> Color {
        match self.transcript.selected_bg {
            Some(color) => color,
            None => mix(self.float_bg, self.fg, SELECTED_MIX_PERMILLE),
        }
    }
}
