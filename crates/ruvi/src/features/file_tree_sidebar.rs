//! The file tree as a sidebar (`file_tree_layout = "sidebar"`). It stays open
//! beside the code and has the keys only while it is focused. Where it does
//! not fit, such as a narrow screen or a plugin's view, it is the box.

use std::cell::Cell;

use ruvi_core::layout::Rect;
use ruvi_core::side_panel::MIN_WIDTH;
use ruvi_tui::ui::{CellGrid, CursorShape, MouseButton, MouseEvent, MouseKind, UiTheme};

use super::FileTree;

/// What the tree keeps about being a sidebar.
#[derive(Debug, Default)]
pub(super) struct Side {
    /// The configured width; `None` for the box.
    configured: Option<u16>,
    /// The width, which dragging the divider changes.
    width: u16,
    /// Whether the sidebar has the keys.
    pub(super) focused: bool,
    /// Where the last frame put the sidebar.
    dock: Cell<Option<Rect>>,
    /// The cursor of the sidebar as last drawn.
    cursor: Cell<Option<((u16, u16), CursorShape)>>,
    dragging: bool,
}

impl Side {
    pub(super) const fn dock(&self) -> Option<Rect> {
        self.dock.get()
    }

    pub(super) const fn is_docked(&self) -> bool {
        self.dock.get().is_some()
    }

    /// Whether an open tree takes the keys: the box always does.
    pub(super) const fn has_keys(&self) -> bool {
        self.configured.is_none() || self.focused
    }
}

impl FileTree {
    /// Takes `file_tree_layout` and `file_tree_width`: a width for a sidebar,
    /// `None` for the box. A dragged width stays until the configured one
    /// changes.
    pub fn set_sidebar(&mut self, width: Option<u16>) {
        if width != self.side.configured {
            self.side.configured = width;
            self.side.width = width.unwrap_or(0);
            self.side.dock.set(None);
        }
    }

    /// Columns the editor is to keep for the tree.
    #[must_use]
    pub const fn sidebar_width(&self) -> Option<u16> {
        if self.open && self.side.configured.is_some() {
            Some(self.side.width)
        } else {
            None
        }
    }

    /// Notes where the sidebar is in the frame being drawn.
    pub fn place(&self, area: Option<Rect>) {
        self.side.dock.set(area);
    }

    /// Gives the sidebar the keys.
    pub fn focus(&mut self) {
        if self.open {
            self.side.focused = true;
            self.refresh();
        }
    }

    /// Gives the keys back to the code; the sidebar stays.
    pub fn leave(&mut self) {
        self.side.focused = false;
        self.pending_keys.clear();
        self.prompt = None;
        self.menu = None;
        self.clear_status();
    }

    /// What opening a file does: a sidebar stays, a box closes.
    pub(super) fn leave_or_close(&mut self) {
        if self.side.is_docked() {
            self.leave();
        } else {
            self.close();
        }
    }

    /// Draws the sidebar where the last [`Self::place`] put it.
    pub fn draw_sidebar(&self, grid: &mut CellGrid, theme: &UiTheme) {
        if self.side.is_docked() {
            self.render_into_grid(grid, theme);
            let cursor = grid.cursor_pos().map(|at| (at, grid.cursor_shape()));
            self.side.cursor.set(cursor);
        }
    }

    /// Puts the terminal's cursor back in a sidebar that has the keys: the
    /// windows are drawn with their own.
    pub(super) fn show_sidebar_cursor(&self, grid: &mut CellGrid) {
        if self.side.focused
            && let Some((at, shape)) = self.side.cursor.get()
        {
            grid.set_cursor(Some(at), shape);
        }
    }

    /// The part of a mouse event that moves between the code and the sidebar,
    /// scrolls it, or drags its divider. Says who handles the rest.
    pub fn sidebar_mouse(&mut self, mouse: MouseEvent) -> SidebarMouse {
        let Some(panel) = self.side.dock() else {
            return SidebarMouse::Editor;
        };
        if self.side.dragging {
            if mouse.kind == MouseKind::Drag(MouseButton::Left) {
                self.side.width = mouse.column.saturating_add(1).max(MIN_WIDTH);
                return SidebarMouse::Taken;
            }
            self.side.dragging = false;
        }
        let inside = mouse.column < panel.width
            && mouse.row >= panel.row
            && mouse.row < panel.row + panel.height;
        match mouse.kind {
            // A name being written is given up; a filter stays applied.
            MouseKind::Down(_) if !inside && self.side.focused => {
                self.leave();
                SidebarMouse::Left
            }
            _ if !inside => SidebarMouse::Editor,
            MouseKind::Down(MouseButton::Left) if mouse.column + 1 == panel.width => {
                self.side.dragging = true;
                SidebarMouse::Taken
            }
            // Not `focus`: reading the folders again could move another entry
            // under the pointer.
            MouseKind::Down(_) => {
                self.side.focused = true;
                SidebarMouse::Tree
            }
            // The wheel scrolls without moving the keys, as between windows.
            MouseKind::ScrollDown | MouseKind::ScrollUp => {
                let _ = self.handle_mouse(mouse, panel.width, panel.row + panel.height);
                SidebarMouse::Taken
            }
            _ => SidebarMouse::Editor,
        }
    }
}

/// Who a mouse event belongs to while the tree is a sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarMouse {
    /// The tree's rows and menu, which now has the keys.
    Tree,
    /// Used up: the divider or the wheel.
    Taken,
    /// A press on the code that took the keys from the sidebar.
    Left,
    /// The editor, as with no sidebar.
    Editor,
}

#[cfg(test)]
#[path = "file_tree_sidebar_tests.rs"]
mod tests;
