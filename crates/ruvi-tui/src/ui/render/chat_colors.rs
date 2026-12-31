//! Colors of the harness chat's panels (decision 0032): the theme sets both
//! `transcript_*` keys or neither, and with neither ruvi mixes them from the
//! theme's float background and text (decision 0033).

use super::{Color, UiTheme};

/// How far a panel's background moves from `float_bg` toward `fg`, in
/// thousandths.
pub const PANEL_MIX_PERMILLE: u16 = 50;
/// How far the selected block's background moves, in thousandths.
pub const SELECTED_MIX_PERMILLE: u16 = 120;

/// How far the ground of a card in a box is from the box to its text.
const CARD_MIX_PERMILLE: u16 = 60;
const PERMILLE: u16 = 1000;

/// The chat colors a theme sets; `None` means derived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChatColors {
    /// `transcript_panel_bg`: a panel's background (your message, a review).
    pub panel_bg: Option<Color>,
    /// `transcript_selected_bg`: the selected block's background.
    pub selected_bg: Option<Color>,
    /// `transcript_selected_fg`: the selected block's text; `None` keeps the
    /// color of each text.
    pub selected_fg: Option<Color>,
}

impl ChatColors {
    /// Neither color set.
    pub const UNSET: Self = Self {
        panel_bg: None,
        selected_bg: None,
        selected_fg: None,
    };
}

/// The box colors a theme sets (decision 0131).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoxColors {
    /// `dialog_bg`: the background of every box; `None` means mixed.
    pub bg: Option<Color>,
    /// `dialog_match_fg`: the letters a search found in a list; `None` keeps
    /// the color of each list.
    pub match_fg: Option<Color>,
    /// `dialog_selected_fg`: the text of the selected row of a list, which
    /// then is a full block of color (decision 0128).
    pub selected_fg: Option<Color>,
}

impl BoxColors {
    /// None of the colors set.
    pub const UNSET: Self = Self {
        bg: None,
        match_fg: None,
        selected_fg: None,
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
    /// A block's background: `dialog_bg`, or `float_bg` moved toward the
    /// text, so that the block stands out from the text behind it without a
    /// border.
    #[must_use]
    pub const fn block_bg(&self) -> Color {
        match self.boxes.bg {
            Some(color) => color,
            None => mix(self.float_bg, self.fg, SELECTED_MIX_PERMILLE),
        }
    }

    /// The ground of a card in a box, between the box's and the one of a
    /// selected row.
    #[must_use]
    pub const fn card_bg(&self) -> Color {
        mix(self.block_bg(), self.fg, CARD_MIX_PERMILLE)
    }

    /// The color of letters that a search found: `dialog_match_fg`, or `own`,
    /// the one of that list.
    #[must_use]
    pub const fn found_fg(&self, own: Color) -> Color {
        match self.boxes.match_fg {
            Some(color) => color,
            None => own,
        }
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
