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
