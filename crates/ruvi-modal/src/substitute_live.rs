//! What the screen shows while a `:s` command is typed: the preview pane, and
//! the highlight on the text that would be replaced.

use super::*;

/// Most changed lines the preview pane lists.
const PREVIEW_LINES: usize = 32;

impl ModalEngine {
    pub(crate) fn update_substitute_preview(&mut self, editor: &mut EditorState) {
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
                    PREVIEW_LINES,
                )
            });
        let Some(live) = live else {
            self.end_substitute_preview(editor);
            return;
        };
        editor.set_substitute_preview(live.preview.map(|p| p.to_snapshot()));
        editor.set_search_highlights(live.matches, None);
        self.substitute_marked = true;
    }

    /// Closes the preview pane and gives the highlight back to the last search.
    pub(crate) fn end_substitute_preview(&mut self, editor: &mut EditorState) {
        editor.set_substitute_preview(None);
        if std::mem::take(&mut self.substitute_marked) {
            self.sync_search_highlights(editor, self.last_current_match);
        }
    }
}
