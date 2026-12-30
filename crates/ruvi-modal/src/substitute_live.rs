//! What the screen shows while a `:s` command is typed: the preview pane, and
//! the highlight on the text that would be replaced.
//!
//! This runs on every key, so its cost must not grow with the file: only the
//! rows on screen are highlighted, and the pane reads a bounded part of the range.

use std::sync::Arc;

use super::*;

const PREVIEW: ex::PreviewLimits = ex::PreviewLimits {
    lines: 32,
    bytes: 128 * 1024,
};

impl ModalEngine {
    pub(crate) fn update_substitute_preview(&mut self, editor: &mut EditorState) {
        let rows = editor.active_visible_rows();
        let live = (self.inccommand == IncCommandMode::Split)
            .then(|| ex::parse_live_substitute(&self.cmdline))
            .flatten()
            .and_then(|spec| {
                let (cursor_row, _) = editor.cursor_row_byte_col();
                ex::live_substitute(
                    editor.active_buffer(),
                    cursor_row.0,
                    &spec,
                    self.search_engine.last_pattern(),
                    self.search_engine.options(),
                    PREVIEW,
                    &rows,
                )
            });
        let Some(live) = live else {
            self.end_substitute_preview(editor);
            return;
        };
        editor.set_substitute_preview(live.preview.map(|p| p.to_snapshot()));
        // No match positions: they would feed the statusline a count of the screen only.
        editor.set_search_highlights_shared(Arc::new(live.matches), Arc::default(), None);
        self.substitute_marked = Some(rows);
    }

    /// Highlights again when the screen moved under a `:s` being typed.
    pub(crate) fn follow_substitute_marks(&mut self, editor: &mut EditorState) {
        let moved = self.substitute_marked.as_ref().is_some_and(|marked| {
            editor.search_buffer() != editor.active_buffer_id()
                || *marked != editor.active_visible_rows()
        });
        if moved {
            self.update_substitute_preview(editor);
        }
    }

    /// Closes the preview pane and gives the highlight back to the last search.
    pub(crate) fn end_substitute_preview(&mut self, editor: &mut EditorState) {
        editor.set_substitute_preview(None);
        if self.substitute_marked.take().is_some() {
            self.sync_search_highlights(editor, self.last_current_match);
        }
    }
}
