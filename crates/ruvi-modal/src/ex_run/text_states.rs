//! Running `g-`, `g+`, `:earlier`, `:later` and `:undo N`.

use ruvi_core::buffer::StateDistance;

use super::*;

impl ModalEngine {
    /// Goes to the text that is `distance` away in time, also to one that
    /// `u` no longer reaches.
    pub(crate) fn go_to_text(
        &mut self,
        back: bool,
        distance: StateDistance,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let Some(number) = editor.active_buffer().change_at(back, distance) else {
            let end = if back { "oldest" } else { "newest" };
            self.status_message.show(format!("Already at {end} change"));
            return Ok(DispatchOutcome::Continue);
        };
        self.go_to_change(number, editor)
    }

    /// Goes to the text that change `number` left, and says which one it is.
    pub(crate) fn go_to_change(
        &mut self,
        number: u64,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let newest = editor.active_buffer().newest_change_number();
        if number > newest {
            return Err(ModalError::InvalidCommandArgs(format!(
                "E830: Undo number {number} not found"
            )));
        }
        editor.go_to_change(number)?;
        clamp_cursor_to_normal_grapheme(editor);
        self.status_message.show(if number == 0 {
            format!("Oldest text, before {newest} changes")
        } else {
            format!("Change {number} of {newest}")
        });
        Ok(DispatchOutcome::Continue)
    }
}
