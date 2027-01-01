//! Options of `config.toml` that are one name out of a few.

use serde::{Deserialize, Serialize};

/// The minimap full-screen code in the map tab starts with
/// (`default_minimap`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultMinimap {
    /// The map of the level the user is in.
    #[default]
    CurrentLevel,
    /// The whole flow's map.
    WholeMap,
}

/// What the map of an explained pull request starts with (`review_map`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewMap {
    /// When something happens, then its steps.
    #[default]
    Steps,
    /// Its files by folder.
    Folders,
}

/// How j and k move in a plugin's chat (`chat_move`, decision 0032).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatMoveName {
    /// A block that fits in `chat_block_max_height` is one step; a taller
    /// one is walked line by line.
    #[default]
    Mixed,
    /// Always one block.
    Block,
    /// Always one line.
    Line,
}

/// Where a search shows the text of the selected file (`picker_layout`,
/// decision 0103).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickerLayout {
    /// Nowhere: only the list, as tall as its results.
    #[default]
    Palette,
    /// At the right of the list; under it on a narrow screen.
    Side,
    /// Under the list.
    Stacked,
}

/// How the messages of diagnostics are drawn (`diagnostic_style`, decision
/// 0123).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticStyle {
    /// As the theme says (`diagnostic_blocks` in its file).
    #[default]
    Theme,
    /// On filled blocks.
    Blocks,
    /// As plain text.
    Text,
}

impl DiagnosticStyle {
    /// Whether to draw blocks; `None` leaves it to the theme.
    #[must_use]
    pub const fn blocks(self) -> Option<bool> {
        match self {
            Self::Theme => None,
            Self::Blocks => Some(true),
            Self::Text => Some(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::RuviConfig;

    #[test]
    fn the_layout_of_the_folders_of_a_map_has_two_names() {
        use ruvi_core::flow::map::MapFoldersLayout;
        for (text, layout) in [
            ("", MapFoldersLayout::Tabs),
            ("map_folders_layout = \"tabs\"", MapFoldersLayout::Tabs),
            ("map_folders_layout = \"side\"", MapFoldersLayout::Side),
        ] {
            let config: RuviConfig = toml::from_str(text).unwrap();
            assert_eq!(config.map_folders_layout, layout);
        }
        assert!(toml::from_str::<RuviConfig>("map_folders_layout = \"no\"").is_err());
    }

    #[test]
    fn the_style_of_diagnostics_reaches_the_windows() {
        for (text, blocks) in [
            ("", None),
            ("diagnostic_style = \"theme\"", None),
            ("diagnostic_style = \"blocks\"", Some(true)),
            ("diagnostic_style = \"text\"", Some(false)),
        ] {
            let config: RuviConfig = toml::from_str(text).unwrap();
            assert_eq!(config.to_window_options().diagnostic_blocks, blocks);
        }
    }
}
