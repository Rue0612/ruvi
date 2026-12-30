//! What the screen shows while a `:s` command is typed: the preview, and
//! the highlight on the text that would be replaced.
//!
//! This runs on every key, so its cost must not grow with the file: only the
//! rows on screen are highlighted, and the pane reads a bounded part of the range.

use std::sync::Arc;

use ruvi_core::editor::SubstitutePreviewSnapshot;

use super::*;

const PREVIEW: ex::PreviewLimits = ex::PreviewLimits {
    lines: 32,
    bytes: 128 * 1024,
};

impl ModalEngine {
    pub(crate) fn update_substitute_preview(&mut self, editor: &mut EditorState) {
        let typing = (self.inccommand == IncCommandMode::Split)
            .then(|| ex::typing_substitute(&self.cmdline))
            .flatten();
        let Some(typing) = typing else {
            self.end_substitute_preview(editor);
            return;
        };
        let rows = editor.active_visible_rows();
        let last_search = self.search_engine.last_pattern();
        let looks = typing.pattern_closed || !typing.spec.pattern.is_empty();
        let live = looks.then(|| {
            let (cursor_row, _) = editor.cursor_row_byte_col();
            let spec = typing.previewed();
            let options = self.search_engine.options();
            let buffer = editor.active_buffer();
            ex::live_substitute(
                buffer,
                cursor_row.0,
                &spec,
                last_search,
                options,
                PREVIEW,
                &rows,
            )
        });
        let live = live.flatten();
        let mut command = typing.shown(last_search, self.key_hints_enabled);
        command.counted = live.is_some();
        let (preview, matches) = live.map_or_else(Default::default, |live| {
            let preview = live.preview.map(|preview| preview.to_snapshot());
            (preview.unwrap_or_default(), live.matches)
        });
        editor.set_substitute_preview(Some(SubstitutePreviewSnapshot { command, ..preview }));
        // No match positions: they would feed the statusline a count of the screen only.
        editor.set_search_highlights_shared(Arc::new(matches), Arc::default(), None);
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
