//! Text on a map of cards, from one of its cells to another.

use ruvi_core::flow::FlowStyle;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::grid::{CellGrid, CellModifiers, Color};
use crate::ui::render::UiTheme;
use crate::ui::sanitize::sanitize_text;

use super::card_ink::Ink;
use super::map::{Canvas, put};

/// Text inside a card, cut with `…` at its end.
pub(super) struct Pen<'a> {
    pub(super) grid: &'a mut CellGrid,
    pub(super) canvas: Canvas,
    pub(super) at: (usize, usize),
    /// The column after the last one it may use.
    pub(super) end: usize,
    pub(super) bg: Color,
    pub(super) ink: Ink,
}

impl Pen<'_> {
    /// Writes `text` as its `style` looks on this card.
    pub(super) fn write_as(&mut self, text: &str, style: FlowStyle, theme: &UiTheme) {
        let (color, weight) = self.ink.of(style, self.bg, theme);
        self.write(text, color, weight);
    }

    pub(super) fn write(&mut self, text: &str, fg: Color, weight: CellModifiers) {
        let clean = sanitize_text(text);
        let style = (fg, self.bg, weight);
        let mut left = clean.as_ref().width();
        for g in clean.graphemes(true) {
            let cells = g.width();
            let room = self.end.saturating_sub(self.at.0);
            if cells == 0 || room == 0 {
                continue;
            }
            if left > room && cells + super::ELLIPSIS.width() > room {
                put(self.grid, self.canvas, self.at, super::ELLIPSIS, style);
                self.at.0 = self.end;
                return;
            }
            put(self.grid, self.canvas, self.at, g, style);
            self.at.0 += cells;
            left -= cells;
        }
    }
}
