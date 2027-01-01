//! The mouse on the `:packages` screen: a left click selects a row and the
//! wheel moves. Clicks elsewhere do nothing.

use std::cell::{Cell, RefCell};

use ruvi_core::layout::Rect;
use ruvi_tui::ui::{MouseButton, MouseEvent, MouseKind};

use super::Packages;

/// Rows moved per mouse wheel notch.
const WHEEL_ROWS: usize = 3;

/// Where the list was last drawn: how far it is scrolled, and the row under
/// each screen line.
#[derive(Default)]
pub(super) struct ListArea {
    pub(super) scroll: Cell<usize>,
    hits: RefCell<Vec<(Rect, usize)>>,
    /// First and last line shown, and how many there are.
    span: Cell<(usize, usize, usize)>,
}

impl ListArea {
    pub(super) fn clear(&self, scroll: usize, height: usize, lines: usize) {
        self.hits.borrow_mut().clear();
        self.span
            .set((scroll + 1, lines.min(scroll + height), lines));
    }

    /// `1–10 of 24` for a list that does not fit.
    pub(super) fn shown(&self) -> Option<(usize, usize, usize)> {
        let (first, last, of) = self.span.get();
        (last.saturating_sub(first) + 1 < of).then_some((first, last, of))
    }

    pub(super) fn push(&self, area: Rect, index: usize) {
        self.hits.borrow_mut().push((area, index));
    }

    fn row_at(&self, row: u16, col: u16) -> Option<usize> {
        self.hits
            .borrow()
            .iter()
            .find(|(area, _)| row == area.row && col >= area.col && col - area.col < area.width)
            .map(|(_, index)| *index)
    }
}

impl Packages {
    /// Returns `true` when the event changed the screen.
    pub(super) fn mouse(&mut self, mouse: MouseEvent) -> bool {
        let full = self.details_full.get();
        match mouse.kind {
            MouseKind::ScrollDown if full => self.scroll_details(WHEEL_ROWS.cast_signed()),
            MouseKind::ScrollUp if full => self.scroll_details(-WHEEL_ROWS.cast_signed()),
            MouseKind::ScrollDown => self.move_selection(WHEEL_ROWS.cast_signed()),
            MouseKind::ScrollUp => self.move_selection(-WHEEL_ROWS.cast_signed()),
            // A question waits for its answer before the selection may move.
            MouseKind::Down(MouseButton::Left) if !full && self.confirm.is_none() => {
                let Some(index) = self.list.row_at(mouse.row, mouse.column) else {
                    return false;
                };
                self.select(index);
            }
            _ => return false,
        }
        true
    }
}
