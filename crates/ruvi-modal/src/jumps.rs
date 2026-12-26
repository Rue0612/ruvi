//! Jumps that report where they went.

use ruvi_core::editor::EditorState;

use crate::ModalEngine;

impl ModalEngine {
    /// `]c` / `[c`: diff hunks in a diff, else Git changes.
    pub(crate) fn jump_change(&mut self, editor: &mut EditorState, forward: bool, count: usize) {
        if let Some(message) = editor.jump_change(forward, count.max(1)) {
            self.status_message.show(message);
        }
    }
}
