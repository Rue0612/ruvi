//! Removing the search highlight, from `:nohlsearch`, `<Esc>` and views that
//! bind `<Esc>` to something else.

use super::*;

impl ModalEngine {
    /// Removes the search highlight and its message, as `:nohlsearch`.
    pub fn clear_search_highlight(&mut self, editor: &mut EditorState) {
        self.search_engine.clear_highlight();
        self.search_highlight_active = false;
        self.last_current_match = None;
        editor.clear_search_highlights();
        self.status_message.clear();
    }
}
