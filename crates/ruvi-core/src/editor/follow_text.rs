//! The cursors of the windows that show a changed text: each stays on the
//! text it was on, and that text at the same height of the window.

use std::path::PathBuf;

use super::{BufferId, EditorState, WindowId, WindowState, cursor_row_byte_col_for};
use crate::buffer::Buffer;
use crate::coords::{CharIdx, VisualRow};
use crate::moved_lines::follow_lines;
use crate::quickfix::QuickfixList;
use crate::tx::InputEdit;

/// Where the cursor of a window was before a change.
pub(super) struct Place {
    window: WindowId,
    byte: usize,
    /// Rows of the window above the cursor. `None` while its layout is held.
    rows_above: Option<usize>,
    /// The cursor was at the end of the text, where a program adds more.
    at_end: bool,
}

impl EditorState {
    /// The places of the windows on `buffer`, but not of `leading`: whoever
    /// makes the change says where that cursor goes.
    pub(super) fn places(&self, buffer: BufferId, leading: Option<WindowId>) -> Vec<Place> {
        let Some(buf) = self.buffers.get(&buffer) else {
            return Vec::new();
        };
        self.windows
            .values()
            .filter(|win| win.buffer_id == buffer && Some(win.id) != leading)
            .map(|win| Place::of(win, buf))
            .collect()
    }

    /// Moves the cursors that were at `places` along with `edits`.
    pub(super) fn follow_text(&mut self, places: &[Place], edits: &[InputEdit]) {
        for place in places {
            let Some(win) = self.windows.get_mut(&place.window) else {
                continue;
            };
            let rope = self.buffers[&win.buffer_id].rope();
            let byte = place.after(edits).min(rope.len_bytes());
            win.cursor = CharIdx(rope.byte_to_char(byte));
        }
    }

    /// Moves the global marks, the jumps and the lists of errors in `buffer`
    /// along with `edits`.
    pub(super) fn follow_places(&mut self, buffer: BufferId, edits: &[InputEdit]) {
        let file = self.buffers.get(&buffer).and_then(Buffer::path);
        // One kept from another session, or from before the file was closed,
        // only has the path.
        let is_here = |id: Option<BufferId>, path: Option<&PathBuf>| {
            id == Some(buffer) || (path.is_some() && path == file)
        };
        let marks = self.global_marks.values_mut();
        let marks = marks.filter(|mark| is_here(mark.buffer_id, mark.path.as_ref()));
        follow_lines(marks.map(|mark| &mut mark.row), edits);

        let error_rows = |list: &'_ mut QuickfixList| {
            let entries = list.entries_mut().iter_mut();
            let entries = entries.filter(|e| is_here(e.buffer_id, Some(&e.path)));
            follow_lines(entries.map(|entry| &mut entry.row), edits);
        };
        error_rows(&mut self.quickfix);
        for win in self.windows.values_mut() {
            error_rows(&mut win.loclist);
            let jumps = win.jumplist.entries_mut().iter_mut();
            let jumps = jumps.filter(|jump| is_here(Some(jump.buffer_id), jump.path.as_ref()));
            follow_lines(jumps.map(|jump| &mut jump.row), edits);
        }
    }

    /// Scrolls the windows of `places` so that the cursor's line stays where
    /// it was in them. Call it after the text was laid out again.
    pub(super) fn keep_heights(&mut self, places: &[Place]) {
        for place in places {
            let Some(win) = self.windows.get_mut(&place.window) else {
                continue;
            };
            let Some(above) = place.rows_above.filter(|_| win.held_layout.is_none()) else {
                continue;
            };
            let buf = &self.buffers[&win.buffer_id];
            win.top_visual_row = VisualRow(cursor_visual_row(win, buf).saturating_sub(above));
            super::ensure_cursor_visible_in_window(win, buf);
        }
    }
}

fn cursor_visual_row(win: &WindowState, buf: &Buffer) -> usize {
    let (row, col) = cursor_row_byte_col_for(win.cursor, buf);
    win.display_map.buffer_to_visual(row, col, buf.rope()).row.0
}

impl Place {
    fn of(win: &WindowState, buf: &Buffer) -> Self {
        let rope = buf.rope();
        let cursor = win.cursor.0.min(rope.len_chars());
        let rows_above = win
            .held_layout
            .is_none()
            .then(|| cursor_visual_row(win, buf).saturating_sub(win.top_visual_row.0));
        Self {
            window: win.id,
            byte: rope.char_to_byte(cursor),
            rows_above,
            at_end: cursor == rope.len_chars(),
        }
    }

    /// The byte after `edits`, each in the coordinates the ones before it left.
    fn after(&self, edits: &[InputEdit]) -> usize {
        edits.iter().fold(self.byte, |at, edit| {
            let inserts = edit.start_byte == edit.old_end_byte;
            if at < edit.start_byte || (at == edit.start_byte && (!inserts || self.at_end)) {
                at
            } else if at < edit.old_end_byte {
                edit.start_byte
            } else {
                at - edit.old_end_byte + edit.new_end_byte
            }
        })
    }
}

#[cfg(test)]
#[path = "follow_text_tests.rs"]
mod tests;
