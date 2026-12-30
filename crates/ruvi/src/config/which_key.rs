//! `which_key_position` and `which_key_rows`: where the key hints panel sits
//! and how many rows of keys it has.

use ruvi_core::editor::{KeyHintsPanel, KeyHintsPosition};
use serde::{Deserialize, Serialize};

use super::RuviConfig;

/// Where the key hints panel sits (`which_key_position`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WhichKeyPositionName {
    /// A band across the bottom.
    #[default]
    Bottom,
    /// A box in the bottom right corner.
    Corner,
}

impl RuviConfig {
    /// The key hints panel's settings.
    #[must_use]
    pub const fn key_hints_panel(&self) -> KeyHintsPanel {
        KeyHintsPanel {
            position: match self.which_key_position {
                WhichKeyPositionName::Bottom => KeyHintsPosition::Bottom,
                WhichKeyPositionName::Corner => KeyHintsPosition::Corner,
            },
            rows: self.which_key_rows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_and_rows_parse_from_toml() {
        let config: RuviConfig =
            toml::from_str("which_key_position = \"corner\"\nwhich_key_rows = 6\n").unwrap();
        let panel = config.key_hints_panel();
        assert_eq!(panel.position, KeyHintsPosition::Corner);
        assert_eq!(panel.rows, 6);
        assert_eq!(
            RuviConfig::default().key_hints_panel(),
            KeyHintsPanel::default()
        );
    }
}
