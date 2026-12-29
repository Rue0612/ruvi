//! Putting inlay hints on buffers and showing them in their windows.

use super::*;
use crate::display_map::InlaySpan;

impl EditorState {
    /// What buffers that were never toggled do (`inlay_hints`).
    pub const fn set_inlay_hints_default(&mut self, shown: bool) {
        self.inlay_hints_default = shown;
    }

    /// Whether buffer `id` should show inlay hints.
    #[must_use]
    pub fn inlay_hints_wanted(&self, id: BufferId) -> bool {
        self.inlay_hint_toggles
            .get(&id)
            .copied()
            .unwrap_or(self.inlay_hints_default)
    }

    /// `<leader>uh`: flips the hints of the active buffer; returns whether
    /// they are on now.
    pub fn toggle_inlay_hints(&mut self) -> bool {
        let id = self.active_buffer_id();
        let shown = !self.inlay_hints_wanted(id);
        self.inlay_hint_toggles.insert(id, shown);
        shown
    }

    /// Replaces the inlay hints of `id`. `spans` are positions in the text of
    /// version `base`, carried to the current text. Returns whether the
    /// screen changed; `false` too when the buffer is gone or its history no
    /// longer reaches `base`.
    pub fn set_inlay_hints(
        &mut self,
        id: BufferId,
        base: BufferVersion,
        mut spans: Vec<InlaySpan>,
    ) -> bool {
        let Some(buf) = self.buffers.get_mut(&id) else {
            return false;
        };
        let Some(changes) = buf.changes_since(base) else {
            return false;
        };
        let mut carried = crate::inlay::Inlays::default();
        carried.replace(spans);
        for change in changes {
            carried.apply(&change.changes);
        }
        spans = carried.spans().to_vec();
        if !buf.set_inlays(spans) {
            return false;
        }
        for win in self.windows.values_mut().filter(|w| w.buffer_id == id) {
            rebuild_window_display_map(win, buf);
            ensure_cursor_visible_in_window(win, buf);
        }
        true
    }
}
