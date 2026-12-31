//! The debugger's colors of a [`super::UiTheme`].

use ruvi_core::breakpoints::BreakpointKind;

use super::Color;

/// The colors of the debugger, `debug_*` in theme files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugTheme {
    /// A breakpoint that stops every time (`debug_breakpoint_fg`).
    pub breakpoint: Color,
    /// A breakpoint with a condition (`debug_condition_fg`).
    pub condition: Color,
    /// A breakpoint that prints a message, what it prints, and the names of
    /// the debugger's own things (`debug_log_fg`).
    pub log: Color,
    /// The line where the program stopped: its sign, its number and the text
    /// that tells it (`debug_stopped_fg`).
    pub stopped_fg: Color,
    /// The background of that line (`debug_stopped_bg`).
    pub stopped_bg: Color,
    /// The value of a variable (`debug_value_fg`).
    pub value: Color,
    /// The value of a variable that changed since the last stop
    /// (`debug_changed_fg`).
    pub changed: Color,
    /// Secondary text in the debugger (`debug_faint_fg`).
    pub faint: Color,
}

impl DebugTheme {
    /// The debugger's colors of the built-in Catppuccin Mocha theme: Red,
    /// Peach, Teal, Yellow and Green.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            breakpoint: Color::Rgb(248, 168, 190),
            condition: Color::Rgb(250, 179, 135),
            log: Color::Rgb(148, 226, 213),
            stopped_fg: Color::Rgb(249, 226, 175),
            stopped_bg: Color::Rgb(58, 56, 46),
            value: Color::Rgb(166, 227, 161),
            changed: Color::Rgb(250, 179, 135),
            faint: Color::Rgb(186, 194, 222),
        }
    }

    /// The debugger's colors of the built-in `high-contrast` theme.
    #[must_use]
    pub const fn high_contrast() -> Self {
        Self {
            breakpoint: Color::Rgb(255, 206, 214),
            condition: Color::Rgb(255, 220, 176),
            log: Color::Rgb(139, 233, 253),
            stopped_fg: Color::Rgb(255, 255, 85),
            stopped_bg: Color::Rgb(98, 92, 0),
            value: Color::Rgb(80, 250, 123),
            changed: Color::Rgb(255, 220, 176),
            faint: Color::Rgb(224, 230, 240),
        }
    }

    /// The color of a sign; `off` is the one of a breakpoint that is off.
    pub(crate) const fn sign_fg(&self, kind: BreakpointKind, off: Color) -> Color {
        match kind {
            BreakpointKind::Plain => self.breakpoint,
            BreakpointKind::Conditional => self.condition,
            BreakpointKind::Log => self.log,
            BreakpointKind::ConditionalOff | BreakpointKind::LogOff => off,
        }
    }
}
