//! The colors of the maps of cards.

use super::contrast::LEAST_CONTRAST;
use super::{Color, PluginRole, UiTheme};

/// The colors of the map tab (decision 0031), `map_*` in theme files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapTheme {
    /// The background of a box (`map_node_bg`).
    pub node_bg: Color,
    /// The background of the selected box (`map_selected_bg`).
    pub selected_bg: Color,
    /// The selected box's line and title, and the tab's title
    /// (`map_selected_fg`). With [`Self::blocks`], all the text of the
    /// selected box and nothing else.
    pub selected_fg: Color,
    /// The line of a group box and its node count (`map_group_fg`).
    pub group_fg: Color,
    /// The links between boxes (`map_link_fg`).
    pub link_fg: Color,
    /// Cards are flat blocks: color is only in their bar and in the fill of
    /// one that waits for the user (`map_blocks`, decision 0129).
    pub blocks: bool,
    /// The fill of a card that waits for the user, with [`Self::blocks`]
    /// (`map_waiting_bg`); the plugin color `warn` when unset.
    pub waiting_bg: Option<Color>,
    /// The fill of `accepted` on a change of a review, with [`Self::blocks`]
    /// (`map_accepted_bg`); the plugin color `ok` when unset.
    pub accepted_bg: Option<Color>,
    /// The same for `rejected` (`map_rejected_bg`); the plugin color `error`
    /// when unset.
    pub rejected_bg: Option<Color>,
}

impl MapTheme {
    /// The map colors of the built-in Catppuccin Mocha theme.
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        Self {
            node_bg: Color::Rgb(49, 50, 68),        // Surface0 #313244
            selected_bg: Color::Rgb(69, 71, 90),    // Surface1 #45475A
            selected_fg: Color::Rgb(180, 190, 254), // Lavender #B4BEFE
            group_fg: Color::Rgb(148, 226, 213),    // Teal #94E2D5
            link_fg: Color::Rgb(108, 112, 134),     // Overlay0 #6C7086
            blocks: false,
            waiting_bg: None,
            accepted_bg: None,
            rejected_bg: None,
        }
    }
}

impl UiTheme {
    /// Text and fill of a card that waits for the user.
    pub(in crate::ui) fn waiting_block(&self) -> (Color, Color) {
        let warn = self.plugin_fg(PluginRole::Warn);
        self.block(self.map.waiting_bg.unwrap_or(warn))
    }

    /// Text and fill of `accepted` on a change.
    pub(in crate::ui) fn accepted_block(&self) -> (Color, Color) {
        let ok = self.plugin_fg(PluginRole::Ok);
        self.block(self.map.accepted_bg.unwrap_or(ok))
    }

    /// Text and fill of `rejected` on a change.
    pub(in crate::ui) fn rejected_block(&self) -> (Color, Color) {
        let error = self.plugin_fg(PluginRole::Error);
        self.block(self.map.rejected_bg.unwrap_or(error))
    }

    /// `fill` with the text that reads best on it before it.
    pub(in crate::ui) fn block(&self, fill: Color) -> (Color, Color) {
        (self.text_on(fill, LEAST_CONTRAST), fill)
    }
}
