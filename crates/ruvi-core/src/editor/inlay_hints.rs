//! Putting inlay hints on buffers and showing them in their windows.

use super::*;
use crate::coords::ByteIdx;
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

    /// Replaces the inlay hints of `id` inside `byte_range` (in `base`'s
    /// coordinates) while preserving hints outside that range. Both `spans`
    /// and `byte_range` are carried across edits from `base` to the current
    /// buffer text.
    ///
    /// Returns whether the screen changed; `false` when the buffer is gone,
    /// its history no longer reaches `base`, or the merged set is unchanged.
    pub fn merge_inlay_hints(
        &mut self,
        id: BufferId,
        base: BufferVersion,
        byte_range: std::ops::Range<usize>,
        spans: Vec<InlaySpan>,
    ) -> bool {
        let Some(buf) = self.buffers.get_mut(&id) else {
            return false;
        };
        let Some(changes) = buf.changes_since(base) else {
            return false;
        };
        let mut carried = crate::inlay::Inlays::default();
        carried.replace(spans);
        let mut start = ByteIdx(byte_range.start);
        let mut end = ByteIdx(byte_range.end);
        for change in changes {
            carried.apply(&change.changes);
            start = change.changes.map_offset(start, crate::tx::Gravity::Left);
            end = change.changes.map_offset(end, crate::tx::Gravity::Right);
        }
        let at_eof = end.0 >= buf.rope().len_bytes();
        let in_range = |pos: ByteIdx| {
            if at_eof {
                pos >= start && pos <= end
            } else {
                pos >= start && pos < end
            }
        };
        let mut merged: Vec<InlaySpan> = buf
            .inlays()
            .spans()
            .iter()
            .filter(|s| !in_range(s.pos))
            .cloned()
            .collect();
        merged.extend(carried.spans().iter().filter(|s| in_range(s.pos)).cloned());
        if !buf.set_inlays(merged) {
            return false;
        }
        for win in self.windows.values_mut().filter(|w| w.buffer_id == id) {
            rebuild_window_display_map(win, buf);
            ensure_cursor_visible_in_window(win, buf);
        }
        true
    }
}
