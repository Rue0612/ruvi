//! Cards on their way from one view of a flow to another. It only guides the
//! eye: a card that looks different on the two views shows as its box and its
//! title until it arrives.

use ruvi_core::flow::map::{MapBox, MapBoxKind, MapPlacement};
use ruvi_core::flow::{FlowBorder, FlowCardState};

use crate::ui::grid::CellGrid;
use crate::ui::render::UiTheme;

use super::card_open_folder::inside;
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
    outer: &UiTheme,
) {
    // The cards that come out of a folder, or go into it, are on its ground.
    let is_folder = |b: &MapBox| {
        let card = b.card.as_ref();
        card.is_some_and(|card| card.border == FlowBorder::OpenFolder)
    };
    // Those that are only under it come before it.
    let mut in_folder = None;
    for moving in cards {
        let card = &moving.card;
        if is_folder(card) {
            in_folder = Some(inside(card, outer));
        }
        let is_tab = matches!(card.kind, MapBoxKind::Tab | MapBoxKind::OpenTab);
        let theme = in_folder.as_ref().filter(|_| !is_folder(card) && !is_tab);
        let theme = theme.unwrap_or(outer);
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
