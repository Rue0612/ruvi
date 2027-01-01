//! Asks the servers for the inlay hints of visible files and hands the answers
//! to the editor (`inlay_hints`, `<leader>uh`).

use std::time::Instant;

use ruvi_core::coords::ByteIdx;
use ruvi_core::display_map::InlaySpan;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_protocols::lsp::inlay::InlayReply;
use ruvi_protocols::lsp::sync::SyncCommand;

use super::sync::LspSync;

/// The command `<leader>uh` runs.
pub const TOGGLE_COMMAND: &str = "lsp.inlay_hints_toggle";

impl LspSync {
    /// Asks about visible files whose text or viewport changed, and takes the
    /// hints off any buffer that no longer shows them. Returns whether the
    /// screen changed.
    pub(super) fn request_inlay_hints(
        &mut self,
        editor: &mut EditorState,
        typing: bool,
        now: Instant,
    ) -> bool {
        let mut changed = false;
        let ids: Vec<BufferId> = editor.buffer_ids().collect();
        for id in ids {
            if !editor.inlay_hints_wanted(id)
                && let Some(buf) = editor.buffer(id)
                && !buf.inlays().spans().is_empty()
            {
                let version = buf.version();
                changed |= editor.set_inlay_hints(id, version, Vec::new());
            }
        }
        let wanted = |id| editor.inlay_hints_wanted(id);
        for lines in self
            .views
            .hints
            .due(editor, &self.tracker, typing, now, wanted)
        {
            self.handle.send(SyncCommand::InlayHints(lines));
        }
        changed
    }

    /// Merges an inlay hint answer for its queried slice onto its buffer.
    pub(super) fn finish_inlay_hints(
        &mut self,
        editor: &mut EditorState,
        reply: InlayReply,
    ) -> bool {
        let Some(hints) = reply.hints else {
            return false;
        };
        let Some(id) = self.tracker.buffer_of(&reply.path) else {
            return false;
        };
        if !editor.inlay_hints_wanted(id) {
            return false;
        }
        let spans = hints
            .into_iter()
            .map(|hint| InlaySpan {
                pos: ByteIdx(hint.byte),
                text: hint.text,
            })
            .collect();
        editor.merge_inlay_hints(id, reply.version, reply.byte_range, spans)
    }
}

#[cfg(test)]
#[path = "hints_tests.rs"]
mod tests;
