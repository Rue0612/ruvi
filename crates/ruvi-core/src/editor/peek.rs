//! Showing another tab without going there, for a list that previews the tab
//! it has selected.

use super::{EditorState, TabId};

impl EditorState {
    /// Runs `draw` with `tab` as the current tab, then puts the current one
    /// back. It is not a visit: the order of use, the jump lists and what the
    /// user left in each tab stay as they were. Without such a tab, `draw`
    /// sees the current one.
    pub fn with_tab_shown<T>(&mut self, tab: TabId, draw: impl FnOnce(&mut Self) -> T) -> T {
        let back = (self.active_tab, self.active_window);
        let Some(window) = self.tab_pages.get(&tab).map(|page| page.active_window) else {
            return draw(self);
        };
        if tab == back.0 {
            return draw(self);
        }
        (self.active_tab, self.active_window) = (tab, window);
        self.refresh_diff_cache();
        let drawn = draw(self);
        (self.active_tab, self.active_window) = back;
        self.refresh_diff_cache();
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shown_tab_is_not_a_visit() {
        let mut editor = EditorState::new();
        editor.open_text("first", None);
        let first = editor.active_tab_id();
        let second = editor.new_tab();
        editor.open_text("second", None);
        let order = editor.recent_windows().to_vec();

        let seen = editor.with_tab_shown(first, |editor| editor.active_tab_id());

        assert_eq!(seen, first);
        assert_eq!(editor.active_tab_id(), second);
        assert_eq!(editor.recent_windows(), order);
    }
}
