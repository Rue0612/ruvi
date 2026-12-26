//! Opening tabs and windows without taking the user there: what arrives
//! while they work must not move them.

use super::EditorState;

impl EditorState {
    /// Runs `work`, which may open and focus tabs and windows, then puts the
    /// focus back and forgets those visits, so they don't count as recently
    /// used.
    pub fn in_background<R>(&mut self, work: impl FnOnce(&mut Self) -> R) -> R {
        let tab = self.active_tab_id();
        let recent = self.window_mru.clone();
        let result = work(self);
        let _ = self.switch_tab(tab);
        self.window_mru = recent;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_in_the_background_keeps_the_focus_and_the_recent_windows() {
        let mut editor = EditorState::new();
        let tab = editor.active_tab_id();
        let recent = editor.recent_windows().to_vec();
        let opened = editor.in_background(EditorState::new_tab);
        assert_eq!(editor.active_tab_id(), tab);
        assert_eq!(editor.recent_windows(), recent);
        assert!(editor.switch_tab(opened));
    }
}
