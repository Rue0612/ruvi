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
    /// A breakpoint that prints a message (`debug_log_fg`).
    pub log: Color,
}

impl DebugTheme {
    /// The debugger's colors of the built-in Catppuccin Mocha theme: Red,
    /// Peach and Teal.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            breakpoint: Color::Rgb(243, 139, 168),
            condition: Color::Rgb(250, 179, 135),
            log: Color::Rgb(148, 226, 213),
        }
    }

    /// The debugger's colors of the built-in `high-contrast` theme.
    #[must_use]
    pub const fn high_contrast() -> Self {
        Self {
            breakpoint: Color::Rgb(255, 85, 85),
            condition: Color::Rgb(255, 184, 108),
            log: Color::Rgb(139, 233, 253),
        }
    }

    pub(crate) const fn sign_fg(&self, kind: BreakpointKind) -> Color {
        match kind {
            BreakpointKind::Plain => self.breakpoint,
            BreakpointKind::Conditional => self.condition,
            BreakpointKind::Log => self.log,
        }
    }
}
