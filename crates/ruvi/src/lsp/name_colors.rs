//! Asks the servers what the names of visible files are, and hands the answers
//! to the editor as colors (`server_colors`).

use std::time::Instant;

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_protocols::lsp::name_colors::ColorsReply;
use ruvi_protocols::lsp::sync::SyncCommand;

use super::sync::LspSync;

impl LspSync {
    /// Asks about visible files whose text or viewport changed. While not
    /// `wanted`, takes the colors off instead. Returns whether the screen
    /// changed.
    pub fn colors_tick(
        &mut self,
        editor: &mut EditorState,
        wanted: bool,
        typing: bool,
        now: Instant,
    ) -> bool {
        let turned_off = self.views.colors_wanted && !wanted;
        self.views.colors_wanted = wanted;
        for lines in (self.views.colors).due(editor, &self.tracker, typing, now, |_| wanted) {
            self.handle.send(SyncCommand::Colors(lines));
        }
        if !turned_off {
            return false;
        }
        let ids: Vec<BufferId> = editor.buffer_ids().collect();
        ids.into_iter().fold(false, |changed, id| {
            editor.clear_server_colors(id) | changed
        })
    }

    /// Puts the answer about some lines on their buffer.
    pub(super) fn finish_colors(&self, editor: &mut EditorState, reply: ColorsReply) -> bool {
        let Some(names) = reply.names.filter(|_| self.views.colors_wanted) else {
            return false;
        };
        self.tracker.buffer_of(&reply.path).is_some_and(|id| {
            editor.merge_server_colors(id, reply.version, reply.byte_range, names)
        })
    }
}

#[cfg(test)]
#[path = "name_colors_tests.rs"]
mod tests;
