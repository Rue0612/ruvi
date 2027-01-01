//! What a card and its texts are painted with. With the theme's `map_blocks`
//! (decision 0129), a color is a flat block or a bar, never a text but the
//! kind of a change (decision 0130): a calm card has plain text, and the
//! selected one and those that wait for the user are one solid block with one
//! color of text.

use ruvi_core::flow::map::{MapBox, MapBoxKind};
use ruvi_core::flow::{FlowBorder, FlowCardState, FlowStyle};

use crate::ui::grid::{CellModifiers, Color};
use crate::ui::render::UiTheme;

use super::card_contrast::muted_on;
use super::card_folder::folder_tint;
use super::card_links::faint;
use super::cards::{BAR, text_color};

/// The bar of a card in blocks, half a cell wide.
pub(super) const BLOCK_BAR: &str = "▌";
/// The bar of a card that waits for the user (non-color cue).
pub(super) const WAITING_BAR: &str = "║";

/// How far the background of a muted card is from the map's to a card's, in
/// thousandths.
const FAINT_CARD: u16 = 800;

/// The color of the texts of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ink {
    /// Each text in the color of its style.
    Styled,
    /// Plain text. What warns is bold.
    Calm,
    /// One color for all of it, on a solid block.
    Block(Color),
}

impl Ink {
    /// The color of a text with no style.
    pub(super) const fn plain(self, theme: &UiTheme) -> Color {
        match self {
            Self::Styled | Self::Calm => theme.fg,
            Self::Block(ink) => ink,
        }
    }

    /// The color and weight of a text of `style` on `bg`.
    pub(super) fn of(self, style: FlowStyle, bg: Color, theme: &UiTheme) -> (Color, CellModifiers) {
        let warns = matches!(style, FlowStyle::Warn | FlowStyle::Risk);
        let color = match (self, style) {
            (Self::Block(ink), _) => ink,
            (_, FlowStyle::Muted) => muted_on(bg, theme),
            (Self::Styled, style) => text_color(style, theme),
            (Self::Calm, FlowStyle::Default) => theme.fg,
            (Self::Calm, _) if warns => theme.fg,
            (Self::Calm, _) => muted_on(bg, theme),
        };
        let weight = if warns {
            CellModifiers::BOLD
        } else {
            CellModifiers::NONE
        };
        (color, weight)
    }
}

/// How a card is painted.
#[derive(Clone, Copy, Debug)]
pub(super) struct Paint {
    /// Its background.
    pub(super) bg: Color,
    pub(super) ink: Ink,
    /// The bar at its left.
    pub(super) bar: &'static str,
    /// What is behind the bar. Behind half a cell, the map's own background
    /// is a gap between the bar and the block.
    pub(super) bar_bg: Color,
    /// Whether the card waits for the user.
    pub(super) waits: bool,
}

impl Paint {
    /// A selected card, or one that `waits` for the user, or any other, whose
    /// background is `own`.
    pub(super) fn new(selected: bool, waits: bool, own: Color, theme: &UiTheme) -> Self {
        let blocks = theme.map.blocks;
        let (ink, bg) = if selected {
            let ink = Ink::Block(theme.map.selected_fg);
            (ink, theme.map.selected_bg)
        } else if waits && blocks {
            let (ink, fill) = theme.waiting_block();
            (Ink::Block(ink), fill)
        } else {
            (Ink::Calm, own)
        };
        let bar = if waits {
            WAITING_BAR
        } else if blocks {
            BLOCK_BAR
        } else {
            BAR
        };
        Self {
            bg,
            ink: if blocks { ink } else { Ink::Styled },
            bar,
            bar_bg: if blocks && (selected || waits) {
                theme.bg
            } else {
                bg
            },
            waits,
        }
    }
}

/// The color and weight that a text of `style` has on a calm card, for the
/// map's own background.
pub(super) fn beside_cards(style: FlowStyle, theme: &UiTheme) -> (Color, CellModifiers) {
    let calm = Paint::new(false, false, theme.bg, theme);
    calm.ink.of(style, theme.bg, theme)
}

/// What card `b` of `color` is painted with.
pub(super) fn card_paint(
    b: &MapBox,
    card: &FlowCardState,
    color: Color,
    is_faint: bool,
    theme: &UiTheme,
) -> Paint {
    let own = match card.border {
        FlowBorder::None | FlowBorder::Folder if b.kind == MapBoxKind::Open => {
            faint(theme, FAINT_CARD)
        }
        FlowBorder::Folder if b.kind == MapBoxKind::Beside && theme.map.blocks => theme.map.node_bg,
        FlowBorder::Folder if !card.label.is_empty() => folder_tint(color, theme),
        FlowBorder::None | FlowBorder::Folder if is_faint => faint(theme, FAINT_CARD),
        FlowBorder::None | FlowBorder::Folder => theme.map.node_bg,
        _ => theme.bg,
    };
    Paint::new(b.selected, is_filled(card), own, theme)
}

/// Whether `card` waits for the user and is one block for it.
fn is_filled(card: &FlowCardState) -> bool {
    card.waits && card.border == FlowBorder::None
}

/// The bar of `card` of `color`. In blocks, one that waits has the color of
/// that block, also when the card is selected.
pub(super) fn bar_color(card: &FlowCardState, color: Color, theme: &UiTheme) -> Color {
    if theme.map.blocks && is_filled(card) {
        return theme.waiting_block().1;
    }
    color
}

/// The color and weight of the title of card `b`. No marker says that it is
/// selected: its background does, and without colors its title is in reverse
/// video.
pub(super) fn title_style(
    b: &MapBox,
    paint: Paint,
    is_faint: bool,
    theme: &UiTheme,
) -> (Color, CellModifiers) {
    let color = if is_faint {
        paint.ink.of(FlowStyle::Muted, paint.bg, theme).0
    } else {
        paint.ink.plain(theme)
    };
    let mut weight = match paint.ink {
        _ if b.selected => CellModifiers::BOLD | CellModifiers::MARKED,
        Ink::Styled => CellModifiers::NONE,
        Ink::Calm | Ink::Block(_) => CellModifiers::BOLD,
    };
    if !b.selected && paint.waits {
        weight |= CellModifiers::UNDERLINE | CellModifiers::MARKED_SUBTLE;
    }
    (color, weight)
}

#[cfg(test)]
#[path = "card_ink_tests.rs"]
mod tests;
