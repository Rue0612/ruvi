//! Where the panel of a quickfix or location list is (`[windows] lists =
//! "panel"`): under the tab's windows, as tall as its entries need. It is a
//! window that takes the focus, but not a split the user arranges.

use super::*;
use crate::layout::{Divider, LayoutNode};
use crate::list_panel::{LIST_PANEL_ROWS, list_chrome};

impl EditorState {
    /// The window that keeps its statusline at the foot of `content`, under
    /// the panels: the only one that is not a panel.
    pub(super) fn window_above_panels(&self, root: &LayoutNode) -> Option<WindowId> {
        let ids = root.window_ids();
        let panels = self.panels_among(&ids);
        if panels.is_empty() || panels.len() + 1 != ids.len() {
            return None;
        }
        ids.into_iter().find(|id| !panels.contains(id))
    }

    /// The row of the screen's statusline: the last of the windows' area, or
    /// the one the debugger moved it to.
    pub(super) const fn statusline_row(&self) -> u16 {
        if let Some(area) = self.last_debug_areas.statusline {
            return area.row;
        }
        let area = self.last_layout_area;
        (area.row + area.height).saturating_sub(1)
    }

    /// The windows of the tab in `root`, laid out in `content`.
    pub(super) fn windows_layout(
        &self,
        root: &LayoutNode,
        content: Rect,
    ) -> (Vec<WindowRect>, Vec<Divider>) {
        let active = self.tab_pages[&self.active_tab].active_window;
        let ids = root.window_ids();
        let panels = self.panels_among(&ids);
        // A list alone in its tab fills it.
        if panels.is_empty() || panels.len() == ids.len() {
            return root.compute_layout_for_active(content, active);
        }
        let mut rest = root.clone();
        for &id in &panels {
            let _ = rest.close_window(id);
        }
        let mut area = content;
        if self.window_above_panels(root).is_some() {
            area.height = area.height.saturating_sub(1);
        }
        let mut strips = Vec::new();
        for &id in panels.iter().rev() {
            let height = self.panel_height(id, area.height);
            area.height -= height;
            let rect = Rect {
                row: area.row + area.height,
                height,
                ..area
            };
            strips.push(WindowRect {
                window_id: id,
                rect,
            });
        }
        let active = if rest.contains_window(active) {
            Some(active)
        } else {
            rest.window_ids().first().copied()
        };
        let (mut rects, dividers) =
            rest.compute_layout_for_active(area, active.unwrap_or(WindowId(0)));
        rects.extend(strips.into_iter().rev());
        (rects, dividers)
    }

    /// The windows of `ids` that are panels.
    pub(super) fn panels_among(&self, ids: &[WindowId]) -> Vec<WindowId> {
        if self.window_placement.mode_for(WindowKind::List) != WindowOpen::Panel {
            return Vec::new();
        }
        ids.iter()
            .copied()
            .filter(|id| self.windows.get(id).is_some_and(|w| w.qf_kind.is_some()))
            .collect()
    }

    /// Rows of the panel of list window `id` when `room` rows are left: what
    /// its entries need, and never more than half of them.
    fn panel_height(&self, id: WindowId, room: u16) -> u16 {
        let entries = self.windows.get(&id).map_or(0, |win| {
            self.buffers
                .get(&win.buffer_id)
                .map_or(0, Buffer::len_lines)
        });
        let rows = u16::try_from(entries).unwrap_or(u16::MAX);
        let (above, below) = list_chrome(room / 2);
        (rows.clamp(1, LIST_PANEL_ROWS) + above + below).min(room / 2)
    }

    /// Closes the panels of the active tab when the focused window is the
    /// only other one, so that closing it doesn't leave them behind.
    pub fn close_panels_left_alone(&mut self) {
        let ids = self.tab_pages[&self.active_tab].root.window_ids();
        let panels = self.panels_among(&ids);
        if panels.contains(&self.active_window) || panels.len() + 1 != ids.len() {
            return;
        }
        for id in panels {
            let Some(kind) = self.windows.get(&id).and_then(|w| w.qf_kind) else {
                continue;
            };
            let _ = self.close_quickfix_window(kind);
        }
    }
}

impl WindowState {
    /// The rows of a window `height` rows tall that don't hold its buffer:
    /// those above the text and those below it.
    #[must_use]
    pub fn rows_around(&self, height: u16) -> (u16, u16) {
        if self.qf_kind.is_some() {
            list_chrome(height)
        } else if self.statusline_below {
            (0, 0)
        } else {
            (0, u16::from(height >= 2))
        }
    }

    /// Rows of buffer text in a window `height` rows tall.
    #[must_use]
    pub fn text_rows(&self, height: u16) -> u16 {
        let (above, below) = self.rows_around(height);
        height.saturating_sub(above + below).max(1)
    }
}

#[cfg(test)]
#[path = "list_layout_tests.rs"]
mod tests;
