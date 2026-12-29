//! Where the key hints panel is drawn and how tall it is (`which_key_position`
//! and `which_key_rows` in `config.toml`).

use super::EditorState;

/// Where the panel sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyHintsPosition {
    /// A band across the bottom of the screen.
    #[default]
    Bottom,
    /// A box at the bottom right, above the status line.
    Corner,
}

/// The key hints panel's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyHintsPanel {
    /// Where the panel sits.
    pub position: KeyHintsPosition,
    /// Rows of keys; `0` picks the position's own number.
    pub rows: u16,
}

impl EditorState {
    /// The key hints panel's settings.
    #[must_use]
    pub const fn key_hints_panel(&self) -> KeyHintsPanel {
        self.key_hints_panel
    }

    /// Sets where the key hints panel is drawn and how tall it is.
    pub const fn set_key_hints_panel(&mut self, panel: KeyHintsPanel) {
        self.key_hints_panel = panel;
    }
}
