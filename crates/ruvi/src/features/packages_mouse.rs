//! The mouse on the `:packages` screen: a left click selects a row and the
//! wheel moves. Clicks elsewhere do nothing.

use std::cell::{Cell, RefCell};

use ruvi_tui::ui::{MouseButton, MouseEvent, MouseKind};

use super::Packages;
use super::layout::Rect;

/// Rows moved per mouse wheel notch.
const WHEEL_ROWS: usize = 3;

/// Where the list was last drawn: how far it is scrolled, and the row under
/// each screen line.
#[derive(Default)]
pub(super) struct ListArea {
    pub(super) scroll: Cell<usize>,
    hits: RefCell<Vec<(Rect, usize)>>,
}

impl ListArea {
    pub(super) fn clear(&self) {
        self.hits.borrow_mut().clear();
    }

    pub(super) fn push(&self, area: Rect, index: usize) {
        self.hits.borrow_mut().push((area, index));
    }

    fn row_at(&self, row: u16, col: u16) -> Option<usize> {
        self.hits
            .borrow()
            .iter()
            .find(|(area, _)| area.contains(row, col))
            .map(|(_, index)| *index)
    }
}

impl Packages {
    /// Returns `true` when the event changed the screen.
    pub(super) fn mouse(&mut self, mouse: MouseEvent) -> bool {
        match mouse.kind {
            MouseKind::ScrollDown => self.move_selection(WHEEL_ROWS.cast_signed()),
            MouseKind::ScrollUp => self.move_selection(-WHEEL_ROWS.cast_signed()),
            // A question waits for its answer before the selection may move.
            MouseKind::Down(MouseButton::Left) if self.confirm.is_none() => {
                let Some(index) = self.list.row_at(mouse.row, mouse.column) else {
                    return false;
                };
                self.selected = index;
            }
            _ => return false,
        }
        true
    }
}
