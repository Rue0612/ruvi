//! Closing windows, tabs and files, and asking about unsaved changes first.

use std::path::Path;

use ruvi_core::buffer::Buffer;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::layout::{LayoutError, SplitAxis};
use ruvi_core::placement::{WindowKind, WindowOpen};
use ruvi_core::project::shown_from_cwd;

use crate::{
    ConfirmChoice, ConfirmPrompt, DispatchOutcome, ExCommand, KeyPress, ModalEngine, ModalError,
    map_layout_error,
};

/// What `:split` with no file says when the screen is not to be divided: the
/// file already has its tab, and a second one would show nothing new.
const ALREADY_OPEN: &str = "This file is already open in this tab";

/// Whether closing the active window would leave none.
pub(crate) fn is_last_window(editor: &EditorState) -> bool {
    editor.active_tab_window_count() <= 1 && editor.tab_count() <= 1
}

impl ModalEngine {
    /// The question about unsaved changes that waits for an answer. Answer
    /// with [`ExCommand::AnswerConfirm`].
    #[must_use]
    pub const fn save_question(&self) -> Option<&ConfirmPrompt> {
        self.pending_confirm.as_ref()
    }

    /// The changed files the waiting question is about.
    #[must_use]
    pub fn save_question_files(&self, editor: &EditorState) -> Vec<BufferId> {
        self.pending_confirm
            .as_ref()
            .map_or_else(Vec::new, |prompt| {
                files_at_stake(&prompt.pending, prompt.closing, editor)
            })
    }

    /// A key typed at the question on the command line. One key never
    /// discards several files.
    pub(crate) fn answer_confirm_key(
        &mut self,
        key: KeyPress,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        match ConfirmPrompt::handle_key(key) {
            Some(ConfirmChoice::Discard) if self.save_question_files(editor).len() > 1 => {
                Ok(DispatchOutcome::Continue)
            }
            Some(choice) => self.answer_confirm(choice, editor),
            None => Ok(DispatchOutcome::Continue),
        }
    }

    pub(crate) fn quit_or_close_window(
        &mut self,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        editor.close_panels_left_alone();
        if !is_last_window(editor) {
            return self.close_or_ask(ExCommand::Quit, editor, EditorState::close_active_window);
        }
        if !editor.any_dirty() {
            return Ok(DispatchOutcome::Quit);
        }
        if !self.confirm_on_ex {
            return Err(ModalError::DirtyBuffer);
        }
        self.start_confirm_prompt(ExCommand::Quit, None, editor);
        Ok(DispatchOutcome::Continue)
    }

    /// `:q!`: closes the window, and drops the unsaved changes of a file that
    /// closes with it.
    pub(crate) fn force_quit(
        &mut self,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        editor.close_panels_left_alone();
        if is_last_window(editor) {
            return Ok(DispatchOutcome::Quit);
        }
        self.exit_visual_on_focus_change();
        match editor.close_active_window() {
            Ok(_) => {}
            Err(LayoutError::UnsavedChanges(file)) => editor.close_file(file),
            Err(err) => return Err(map_layout_error(err)),
        }
        Ok(DispatchOutcome::Continue)
    }

    /// Closes something with `close`. When a file with unsaved changes would
    /// close, asks first and runs `cmd` again after the answer.
    pub(crate) fn close_or_ask<T>(
        &mut self,
        cmd: ExCommand,
        editor: &mut EditorState,
        close: impl FnOnce(&mut EditorState) -> Result<T, LayoutError>,
    ) -> Result<DispatchOutcome, ModalError> {
        self.exit_visual_on_focus_change();
        match close(editor) {
            Ok(_) => {}
            Err(LayoutError::UnsavedChanges(file)) => self.ask_before_closing(cmd, file, editor),
            Err(err) => return Err(map_layout_error(err)),
        }
        Ok(DispatchOutcome::Continue)
    }

    /// Closes file `id`, as the list of open files does. One with unsaved
    /// changes is asked about first, on screen.
    pub fn close_listed_file(&mut self, id: BufferId, editor: &mut EditorState) {
        self.exit_visual_on_focus_change();
        if editor.buffer(id).is_some_and(Buffer::is_dirty) {
            self.ask_before_closing(ExCommand::BufDelete { force: false }, id, editor);
        } else {
            editor.close_file(id);
        }
    }

    /// Goes to `file` and asks what to do with its unsaved changes before
    /// `cmd` closes it.
    pub(crate) fn ask_before_closing(
        &mut self,
        cmd: ExCommand,
        file: BufferId,
        editor: &mut EditorState,
    ) {
        editor.go_to_buffer(file);
        self.start_confirm_prompt(cmd, Some(file), editor);
    }

    /// Closes tab `tab` for a click on it. A file with unsaved changes is
    /// asked about first, on screen.
    ///
    /// # Errors
    /// When it is the last tab.
    pub fn close_tab(
        &mut self,
        tab: ruvi_core::editor::TabId,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        match editor.close_tab_by_id(tab) {
            Ok(_) => Ok(()),
            Err(LayoutError::UnsavedChanges(file)) => {
                self.exit_visual_on_focus_change();
                editor.switch_tab(tab);
                self.ask_before_closing(ExCommand::TabClose, file, editor);
                Ok(())
            }
            Err(err) => Err(map_layout_error(err)),
        }
    }

    /// Puts the question about `pending` on the command line. `closing` is the
    /// file it would close, when it closes only that one.
    pub(crate) fn start_confirm_prompt(
        &mut self,
        pending: ExCommand,
        closing: Option<BufferId>,
        editor: &mut EditorState,
    ) {
        let buffer = match &pending {
            ExCommand::Quit | ExCommand::QuitAll if !editor.active_buffer().is_dirty() => editor
                .buffer_ids()
                .filter_map(|id| editor.buffer(id))
                .find(|b| b.is_dirty()),
            _ => Some(editor.active_buffer()),
        };
        let name = buffer
            .and_then(Buffer::path)
            .map(|p| shown_from_cwd(p).display().to_string());
        let mut prompt = ConfirmPrompt::for_dirty_command(pending, name.as_deref());
        prompt.closing = closing;
        let several = files_at_stake(&prompt.pending, closing, editor).len();
        if several > 1 {
            prompt.message = format!("Save changes to {several} files? [S]ave / [C]ancel");
        }
        editor.set_confirm_prompt(Some(prompt.message.clone()));
        self.status_message.prompt(prompt.message.clone());
        self.pending_confirm = Some(prompt);
    }

    /// Carries out the user's answer about unsaved changes.
    pub(crate) fn answer_confirm(
        &mut self,
        choice: ConfirmChoice,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let Some(prompt) = self.pending_confirm.take() else {
            return Ok(DispatchOutcome::Continue);
        };
        editor.set_confirm_prompt(None);
        self.status_message.clear();
        // The answer is about this file, wherever the user is by now.
        if let Some(file) = prompt.closing
            && !editor.go_to_buffer(file)
        {
            return Ok(DispatchOutcome::Continue);
        }
        match (choice, prompt.closing) {
            (ConfirmChoice::Cancel, _) => {
                self.drop_queued_ex();
                Ok(DispatchOutcome::Continue)
            }
            (ConfirmChoice::Save, _) => self.save_then(prompt.pending, editor),
            (ConfirmChoice::Discard, None) => {
                let forced = ConfirmPrompt::discard_variant(&prompt.pending);
                self.execute_ex_command(forced, editor)
            }
            (ConfirmChoice::Discard, Some(file)) => {
                let tab = editor.active_tab_id();
                editor.close_file(file);
                // The tab's other files may have unsaved changes too.
                if prompt.pending == ExCommand::TabClose && editor.tabs().contains_key(&tab) {
                    editor.switch_tab(tab);
                    return self.execute_ex_command(prompt.pending, editor);
                }
                Ok(DispatchOutcome::Continue)
            }
        }
    }

    /// `:split`, `:vsplit` and their keys, with the file to show there. The
    /// screen is divided only when the frontend's placement says so, which
    /// the terminal's never does (decision 0051).
    pub(crate) fn open_split(
        &mut self,
        axis: SplitAxis,
        path: Option<&str>,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        self.exit_visual_on_focus_change();
        let place_second = match axis {
            SplitAxis::Horizontal => editor.splitbelow(),
            SplitAxis::Vertical => editor.splitright(),
        };
        if let Some(path) = path {
            let kind = WindowKind::Split;
            editor.open_file_in_window(Path::new(path), kind, axis, place_second)?;
            self.warn_if_guarded(editor);
        } else if editor.window_placement().mode_for(WindowKind::Split) == WindowOpen::Tab {
            self.show_message(ALREADY_OPEN.to_owned());
        } else {
            editor.split_active(axis, place_second);
        }
        Ok(DispatchOutcome::Continue)
    }
}

/// The changed files an answer about `pending` acts on: the one that closes,
/// the current one for `:e`, or all of them when Ruvi quits.
fn files_at_stake(
    pending: &ExCommand,
    closing: Option<BufferId>,
    editor: &EditorState,
) -> Vec<BufferId> {
    let only = closing
        .or_else(|| matches!(pending, ExCommand::Edit(_)).then(|| editor.active_buffer_id()));
    editor
        .buffer_ids()
        .filter(|&id| only.is_none_or(|only| only == id))
        .filter(|&id| editor.buffer(id).is_some_and(Buffer::is_dirty))
        .collect()
}

pub(crate) fn needs_confirm_prompt(cmd: &ExCommand, editor: &EditorState) -> bool {
    match cmd {
        ExCommand::Quit => is_last_window(editor) && editor.any_dirty(),
        ExCommand::WriteQuit
        | ExCommand::ForceWriteQuit
        | ExCommand::Exit
        | ExCommand::ForceExit => {
            let active = editor.active_buffer_id();
            is_last_window(editor)
                && editor
                    .buffer_ids()
                    .any(|id| id != active && editor.buffer(id).is_some_and(Buffer::is_dirty))
        }
        ExCommand::QuitAll => editor.any_dirty(),
        ExCommand::Edit(None) => editor.active_buffer().is_dirty(),
        ExCommand::Confirm(inner) => needs_confirm_prompt(inner, editor),
        _ => false,
    }
}
