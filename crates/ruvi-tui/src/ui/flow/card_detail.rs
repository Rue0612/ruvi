//! The explanation beside the card of the one part a map is of, and what the
//! rows of cards over and under the two are.

use ruvi_core::flow::map::MapLayout;
use ruvi_core::flow::{FlowSpan, FlowStyle};

use crate::ui::grid::{CellGrid, CellModifiers};
use crate::ui::render::UiTheme;

use super::card_contrast::muted_on;
use super::card_ink::{Ink, Paint};
use super::card_pen::Pen;
use super::layers::style_color;
use super::map::{Canvas, put};

/// Draws the explanation of `map`, if it has one. While cards glide over it,
/// `is_still` is false and only its box shows.
pub(super) fn draw_detail(
    map: &MapLayout,
    is_still: bool,
    canvas: Canvas,
    grid: &mut CellGrid,
    theme: &UiTheme,
) {
    let Some(detail) = &map.detail else {
        return;
    };
    let bar = style_color(FlowStyle::Info, theme);
    let paint = Paint::new(false, false, theme.map.node_bg, theme);
    let style = (bar, paint.bg, CellModifiers::NONE);
    for y in detail.y..detail.y + detail.height {
        put(grid, canvas, (detail.x, y), paint.bar, style);
        for x in detail.x + 1..detail.x + detail.width {
            put(grid, canvas, (x, y), " ", style);
        }
    }
    let rows: &[FlowSpan] = if is_still { &detail.rows } else { &[] };
    for (y, row) in (detail.y + 1..).zip(rows) {
        let mut pen = Pen {
            grid,
            canvas,
            at: (detail.text_x(), y),
            end: detail.x + detail.width,
            bg: paint.bg,
            ink: paint.ink,
        };
        pen.write_as(&row.text, row.style, theme);
    }
}

/// Writes what the rows of cards are.
pub(super) fn draw_captions(map: &MapLayout, canvas: Canvas, grid: &mut CellGrid, theme: &UiTheme) {
    for caption in &map.captions {
        let mut pen = Pen {
            grid,
            canvas,
            at: (caption.x, caption.y),
            end: map.width,
            bg: theme.bg,
            ink: Ink::Styled,
        };
        let color = muted_on(theme.bg, theme);
        pen.write(&caption.text, color, CellModifiers::NONE);
    }
}
