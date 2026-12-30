//! Cards on their way from one view of a flow to another. It only guides the
//! eye: a card that looks different on the two views shows as its box and its
//! title until it arrives.

use ruvi_core::flow::FlowCardState;
use ruvi_core::flow::map::{MapBox, MapPlacement};

use crate::ui::grid::CellGrid;
use crate::ui::render::UiTheme;

use super::cards::{CardPlace, draw_card};
use super::map::Canvas;

/// A card on its way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovingCard {
    /// The card, at the size it has now. Its own place says nothing.
    pub card: MapBox,
    /// The column and row it shows at, counted from the top left of the
    /// cards' part of the tab.
    pub at: (isize, isize),
}

impl MovingCard {
    /// `card` with nothing but its box, its bar and its title.
    #[must_use]
    pub fn plain(card: &MapBox) -> MapBox {
        let state = card.card.as_ref();
        let state = state.map(|state| FlowCardState {
            border: state.border,
            style: state.style,
            ..FlowCardState::default()
        });
        MapBox {
            card: state,
            ..card.clone()
        }
    }
}

/// Draws `cards`, the last one on top.
pub(super) fn draw_moving(
    cards: &[MovingCard],
    place: CardPlace,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    for moving in cards {
        let card = &moving.card;
        let origin = (
            card.x.cast_signed() - moving.at.0,
            card.y.cast_signed() - moving.at.1,
        );
        let canvas = Canvas {
            placement: MapPlacement::at(origin),
            ..canvas
        };
        draw_card((card, place), canvas, grid, theme);
    }
}
