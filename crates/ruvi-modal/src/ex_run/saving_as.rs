//! `:saveas` and `:enew`.

use super::*;

impl ModalEngine {
    /// `:saveas`: writes the text to `path`, which is its file from then on.
    pub(crate) fn save_as(
        &mut self,
        path: &str,
        force: bool,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let saved = editor.save_active_as(Path::new(path), force)?;
        self.tell_written(&saved, editor);
        Ok(DispatchOutcome::Continue)
    }

    /// `:enew`: an empty text in a tab of its own, so nothing is lost.
    pub(crate) fn open_empty(&mut self, editor: &mut EditorState) -> DispatchOutcome {
        self.exit_visual_on_focus_change();
        editor.open_empty();
        self.sync_search_highlights(editor, None);
        DispatchOutcome::Continue
    }
}
