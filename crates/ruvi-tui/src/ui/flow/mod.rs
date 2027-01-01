//! Theme-only TUI renderer for [`ruvi_core::flow::FlowSnapshot`] (AGENTS.md rule 4).
//!
//! Renders the step card ([`render_flow`]) and the map tab (decision
//! 0031) using exclusively [`UiTheme`] keys.

mod board;
mod card_beside;
mod card_detail;
mod card_folder;
mod card_ink;
mod card_joints;
mod card_keys;
mod card_links;
mod card_links_cache;
mod card_menu;
mod card_more;
mod card_moving;
mod card_open_folder;
mod card_pen;
mod card_route;
mod card_search;
mod card_text;
mod card_typing;
mod cards;
mod folder_row;
mod folders;
mod grid_links;
pub(super) mod layers;
pub(super) mod map;
mod path_joints;
mod place;
mod step_card;
mod tree_box;
mod views;

use crate::ui::PluginRole;
use ruvi_core::flow::FlowNodeKind;

use crate::ui::grid::{CellModifiers, Color};
pub(super) use crate::ui::overlays::ELLIPSIS;
use crate::ui::overlays::Span;
use crate::ui::render::UiTheme;

pub use self::card_keys::keys_fit;
pub use self::card_menu::{CardMenuHit, hit_test_card_menu, render_card_menu};
pub use self::card_moving::MovingCard;
pub use self::card_typing::render_card_typing;
pub use self::cards::{CardsFrame, GlidingCard, cards_canvas, hit_test_cards, render_cards};
pub use self::layers::FlowMapHit;
pub use self::map::{
    MAP_HEADER_ROWS, hit_test_map_tab, map_canvas, render_map_tab, render_minimap,
};

pub use self::place::{PLACE_ROWS, render_place};
pub use self::step_card::render_flow;
pub use self::views::{ViewNames, WaitingCards, hit_test_views};

pub(super) const RESERVED_BOTTOM_ROWS: u16 = 2;
pub(super) const MIN_OVERLAY_COLS: u16 = 20;
pub(super) const MIN_OVERLAY_ROWS: u16 = 6;
pub(super) const BORDER: u16 = 2;
pub(super) const PADDING: u16 = 1;

pub(crate) const fn kind_color(kind: FlowNodeKind, theme: &UiTheme) -> Color {
    match kind {
        FlowNodeKind::Explain => theme.plugin_fg(PluginRole::Info),
        FlowNodeKind::Risk => theme.plugin_fg(PluginRole::Error),
        FlowNodeKind::Question => theme.plugin_fg(PluginRole::Warn),
        FlowNodeKind::Tip => theme.plugin_fg(PluginRole::Ok),
    }
}

pub(super) fn styled(text: impl Into<String>, fg: Color, mods: CellModifiers) -> Span {
    (text.into(), fg, mods)
}

pub(super) fn plain(text: impl Into<String>, fg: Color) -> Span {
    (text.into(), fg, CellModifiers::NONE)
}

#[cfg(test)]
#[path = "../flow_tests.rs"]
mod tests;
