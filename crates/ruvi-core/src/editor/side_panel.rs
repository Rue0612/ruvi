//! The panel beside the windows ([`crate::side_panel`]) in the editor's
//! layout.

use super::EditorState;
use crate::layout::{NavDirection, Rect};

/// What the editor keeps about the panel.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SidePanelState {
    /// Columns its owner asked for.
    wanted: Option<u16>,
    /// A window move to the left ran into the panel.
    entered: bool,
}

impl EditorState {
    /// Keeps `wanted` columns for a panel at the left; `None` gives them back
    /// to the windows.
    pub const fn set_side_panel(&mut self, wanted: Option<u16>) {
        self.side_panel.wanted = wanted;
    }

    /// Where the panel is on a screen of `term_cols` x `term_rows`. It shows
    /// only next to files, not next to a view that Ruvi draws, such as a
    /// plugin's chat. Under a single window, also one with lists under it, the
    /// statusline is as wide as the screen, so the panel ends above it.
    #[must_use]
    pub fn side_panel(&self, term_cols: u16, term_rows: u16) -> Option<Rect> {
        let content = self.screen_content(term_cols, term_rows);
        let mut panel = self.split_side_panel(content).1?;
        let root = &self.tab_pages[&self.active_tab].root;
        if root.window_ids().len() == 1 || self.window_above_panels(root).is_some() {
            panel.height -= 1;
        }
        Some(panel)
    }

    pub(super) fn split_side_panel(&self, content: Rect) -> (Rect, Option<Rect>) {
        match self.side_panel.wanted {
            Some(wanted)
                if !self.is_view_buffer(self.active_buffer_id()) && !self.debug_panel_open() =>
            {
                crate::side_panel::split(content, wanted)
            }
            _ => (content, None),
        }
    }

    /// Whether the last layout had a panel: only a panel moves the windows off
    /// the first column.
    pub(super) const fn side_panel_shown(&self) -> bool {
        self.last_layout_area.col > 0
    }

    /// Notes a move to the left from a window that has no window there, for
    /// the panel's owner to take.
    pub(super) const fn enter_side_panel(&mut self, dir: NavDirection) {
        if matches!(dir, NavDirection::Left) && self.side_panel_shown() {
            self.side_panel.entered = true;
        }
    }

    /// Whether a window move asked for the panel since the last call.
    pub const fn take_side_panel_entry(&mut self) -> bool {
        let entered = self.side_panel.entered;
        self.side_panel.entered = false;
        entered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_moves_the_windows_and_ends_above_a_single_statusline() {
        let mut editor = EditorState::new();
        let (_, _, full) = editor.compute_tab_layout(100, 30);
        assert_eq!(editor.side_panel(100, 30), None);
        editor.set_side_panel(Some(30));
        let (rects, _, area) = editor.compute_tab_layout(100, 30);
        assert_eq!((area.col, area.width), (30, 70));
        assert_eq!(rects[0].rect, area);
        let panel = editor.side_panel(100, 30).unwrap();
        assert_eq!(panel.height, full.height - 1);
    }

    #[test]
    fn the_panel_ends_above_the_statusline_with_a_list_open_too() {
        let mut editor = EditorState::new();
        editor.set_side_panel(Some(30));
        editor.set_window_placement(crate::editor::WindowPlacement::default());
        editor.open_quickfix_window(crate::editor::QfWindowKind::Quickfix);
        let (rects, _, area) = editor.compute_tab_layout(100, 30);
        assert_eq!(rects.len(), 2);
        let panel = editor.side_panel(100, 30).unwrap();
        assert_eq!(panel.height, area.height - 1);
    }

    #[test]
    fn a_move_left_from_the_first_window_enters_the_panel() {
        let mut editor = EditorState::new();
        editor.set_side_panel(Some(30));
        editor.sync_visible_viewports(100, 30, |_, _| 0);
        let area = editor.last_layout_area();
        editor.focus_window_direction(NavDirection::Right, area);
        assert!(!editor.take_side_panel_entry());
        editor.focus_window_direction(NavDirection::Left, area);
        assert!(editor.take_side_panel_entry());
        assert!(!editor.take_side_panel_entry());
    }
}
