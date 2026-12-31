//! Running `:earlier` and `:later`.

use ruvi_core::buffer::StateDistance;

use super::*;

impl ModalEngine {
    /// Undoes or redoes changes until the text is `distance` away, and says
    /// how many.
    pub(crate) fn go_to_text(
        &mut self,
        back: bool,
        distance: StateDistance,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let buffer = editor.active_buffer();
        let steps = if back {
            buffer.changes_back(distance)
        } else {
            buffer.changes_ahead(distance)
        };
        for _ in 0..steps {
            if back {
                editor.undo_active()?;
            } else {
                editor.redo_active()?;
            }
        }
        clamp_cursor_to_normal_grapheme(editor);
        let message = match (steps, back) {
            (0, true) => "Already at oldest change".to_owned(),
            (0, false) => "Already at newest change".to_owned(),
            (1, true) => "1 change undone".to_owned(),
            (1, false) => "1 change redone".to_owned(),
            (_, true) => format!("{steps} changes undone"),
            (_, false) => format!("{steps} changes redone"),
        };
        self.status_message.show(message);
        Ok(DispatchOutcome::Continue)
    }
}
