//! Shared quit/window-close and `:confirm` guard helpers for Ex commands.

use ruvi_core::buffer::Buffer;
use ruvi_core::editor::EditorState;

use crate::{DispatchOutcome, ExCommand, ModalEngine, ModalError, map_layout_error};

impl ModalEngine {
    pub(crate) fn quit_or_close_window(
        &mut self,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        if editor.active_tab_window_count() > 1 || editor.tab_count() > 1 {
            self.exit_visual_on_focus_change();
            editor.close_active_window().map_err(map_layout_error)?;
            Ok(DispatchOutcome::Continue)
        } else if editor.any_dirty() {
            if self.confirm_on_ex {
                self.start_confirm_prompt(ExCommand::Quit, editor);
                Ok(DispatchOutcome::Continue)
            } else {
                Err(ModalError::DirtyBuffer)
            }
        } else {
            Ok(DispatchOutcome::Quit)
        }
    }
}

pub(crate) fn needs_confirm_prompt(cmd: &ExCommand, editor: &EditorState) -> bool {
    match cmd {
        ExCommand::Quit => {
            editor.active_tab_window_count() <= 1 && editor.tab_count() <= 1 && editor.any_dirty()
        }
        ExCommand::WriteQuit
        | ExCommand::ForceWriteQuit
        | ExCommand::Exit
        | ExCommand::ForceExit => {
            let active = editor.active_buffer_id();
            editor.active_tab_window_count() <= 1
                && editor.tab_count() <= 1
                && editor
                    .buffer_ids()
                    .any(|id| id != active && editor.buffer(id).is_some_and(Buffer::is_dirty))
        }
        ExCommand::QuitAll => editor.any_dirty(),
        ExCommand::BufDelete { force: false } | ExCommand::Edit(_) => {
            editor.active_buffer().is_dirty()
        }
        ExCommand::Confirm(inner) => needs_confirm_prompt(inner, editor),
        _ => false,
    }
}
