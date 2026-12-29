//! A left click on the list of packages selects the row under it.

use std::cell::Cell;

use ruvi_tui::ui::MouseEvent;

use super::Packages;

/// The list as the last frame drew it.
#[derive(Debug, Default)]
pub(super) struct ListArea {
    /// The first package on screen.
    pub(super) scroll: Cell<usize>,
    /// Top row, left column, width and rows of the packages drawn.
    pub(super) at: Cell<(u16, u16, usize, usize)>,
}

impl Packages {
    /// Selects the package drawn under `mouse`. A click while a removal waits
    /// for its answer does nothing. Returns whether it was on a package.
    pub(super) fn click(&mut self, mouse: MouseEvent) -> bool {
        let (top, left, width, rows) = self.list.at.get();
        let Some((below, right)) = mouse
            .row
            .checked_sub(top)
            .zip(mouse.column.checked_sub(left))
        else {
            return false;
        };
        let index = self.list.scroll.get() + usize::from(below);
        let on_a_package =
            usize::from(below) < rows && usize::from(right) < width && index < self.visible_len();
        if on_a_package && self.confirm_remove.is_none() {
            self.selected = index;
            return true;
        }
        false
    }
}

#[cfg(test)]
#[path = "packages_mouse_tests.rs"]
mod tests;
