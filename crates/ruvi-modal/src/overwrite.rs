//! Writing over a file that changed on disk since it was read: the command
//! stops, the user is asked, and the command runs again with the answer
//! (Neovim's "Do you really want to write to it").

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ruvi_core::buffer::Buffer;
use ruvi_core::disk_stamp::DiskStamp;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::io::{self, IoError};

use crate::ex::Typed;
use crate::{DispatchOutcome, ExCommand, ModalEngine, ModalError};

/// The user's answer about a file that changed on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverwriteAnswer {
    /// Write it, then go on with the command.
    Overwrite,
    /// Leave this file and ask about the next one.
    Skip,
    /// Stop the command: nothing else is asked or written.
    Cancel,
}

/// What to run again once the question is answered.
#[derive(Clone, Debug)]
enum Retry {
    Command(ExCommand),
    /// The "save" answer of `:confirm`, then its command.
    ConfirmSave(ExCommand),
}

#[derive(Debug)]
struct Question {
    retry: Retry,
    buffer: BufferId,
    path: PathBuf,
    /// What the file held when the question was asked. A "yes" covers only
    /// this, so a later change is asked about again.
    found: DiskStamp,
}

#[derive(Debug, Default)]
pub(crate) struct Overwrite {
    question: Option<Question>,
    /// Buffers the user said not to write, until the command is over.
    declined: BTreeSet<BufferId>,
}

/// Saves every modified buffer. One that can't be written, such as a file
/// without a name, does not keep the others from being saved; its error is
/// returned afterwards. A file that changed on disk goes first, to be asked
/// about.
pub(crate) fn save_all(editor: &mut EditorState) -> Result<(), ModalError> {
    let ids: Vec<BufferId> = editor.buffer_ids().collect();
    let mut changed = None;
    let mut failed = None;
    for id in ids {
        if editor.buffer(id).is_some_and(Buffer::is_dirty)
            && let Some(buf) = editor.buffer_mut(id)
        {
            match io::save_file(buf, None, false) {
                Ok(_) => {}
                Err(err @ IoError::ChangedOnDisk(_)) => {
                    changed.get_or_insert(err);
                }
                Err(err) => {
                    failed.get_or_insert(err);
                }
            }
        }
    }
    changed.or(failed).map_or(Ok(()), |err| Err(err.into()))
}

/// The buffer of `path` that may be asked about, else another modified one
/// whose file changed, for the commands that write them all.
fn next_changed(
    editor: &EditorState,
    declined: &BTreeSet<BufferId>,
    path: &Path,
) -> Option<(BufferId, PathBuf)> {
    let changed = |id: BufferId| {
        let buf = editor.buffer(id)?;
        let own = buf.path()?;
        (!declined.contains(&id) && buf.disk_stamp().would_lose(own)).then(|| (id, own.clone()))
    };
    let named = |id: &BufferId| {
        editor
            .buffer(*id)
            .and_then(Buffer::path)
            .map(PathBuf::as_path)
            == Some(path)
    };
    let active = editor.active_buffer_id();
    Some(active)
        .filter(named)
        .or_else(|| editor.buffer_ids().find(named))
        .and_then(changed)
        .or_else(|| {
            editor
                .buffer_ids()
                .filter(|&id| editor.buffer(id).is_some_and(Buffer::is_dirty))
                .find_map(changed)
        })
}

impl ModalEngine {
    /// Whether the command has other changed files to ask about after this
    /// one, so that skipping it differs from cancelling.
    #[must_use]
    pub fn overwrite_has_more(&self, editor: &EditorState) -> bool {
        let Some(question) = &self.overwrite.question else {
            return false;
        };
        let mut skipped = self.overwrite.declined.clone();
        skipped.insert(question.buffer);
        next_changed(editor, &skipped, &question.path).is_some()
    }

    /// The changed file the user has to be asked about, if a write stopped
    /// at one. Answer with [`ExCommand::AnswerOverwrite`].
    #[must_use]
    pub fn overwrite_question(&self) -> Option<&Path> {
        self.overwrite.question.as_ref().map(|q| q.path.as_path())
    }

    /// [`Self::run_ex_command`], noting a question when it stopped at a
    /// changed file.
    pub(crate) fn execute_ex_command(
        &mut self,
        cmd: ExCommand,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        if !matches!(cmd, ExCommand::AnswerOverwrite(_)) {
            self.overwrite = Overwrite::default();
        }
        // The commands of a sequence each note their own file.
        let retry = (!matches!(cmd, ExCommand::Sequence { .. })).then(|| cmd.clone());
        let result = self.run_ex_command(cmd, editor);
        if let Some(retry) = retry {
            self.note_changed(&result, Retry::Command(retry), editor);
        }
        if result.is_err() {
            self.drop_queued_ex();
        }
        result
    }

    /// Saves what `:confirm` asked about, then runs its command.
    pub(crate) fn save_then(
        &mut self,
        pending: ExCommand,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let quits = match pending {
            ExCommand::QuitAll => true,
            ExCommand::Quit => crate::closing::is_last_window(editor),
            _ => false,
        };
        let saved = if quits {
            save_all(editor)
        } else if editor.active_buffer().is_dirty() {
            self.save_buffer(editor, None, false)
        } else {
            Ok(())
        };
        let retry = Retry::ConfirmSave(pending.clone());
        let result = match saved {
            Ok(()) => self.execute_ex_command(pending, editor),
            Err(err) => Err(err),
        };
        self.note_changed(&result, retry, editor);
        result
    }

    /// Goes on with `rest` once the question about writing `command` is
    /// answered.
    pub(crate) fn retry_with_rest(&mut self, command: &ExCommand, rest: &str, typed: Typed) {
        if let Some(question) = &mut self.overwrite.question
            && let Retry::Command(retried) = &mut question.retry
            && retried == command
            && !rest.is_empty()
        {
            *retried = ExCommand::Sequence {
                first: Box::new(command.clone()),
                rest: rest.to_owned(),
                typed,
            };
        }
    }

    fn note_changed(
        &mut self,
        result: &Result<DispatchOutcome, ModalError>,
        retry: Retry,
        editor: &EditorState,
    ) {
        let Err(ModalError::Io(IoError::ChangedOnDisk(path))) = result else {
            return;
        };
        if self.overwrite.question.is_some() {
            return;
        }
        self.overwrite.question =
            next_changed(editor, &self.overwrite.declined, path).map(|(buffer, path)| Question {
                retry,
                buffer,
                found: DiskStamp::read(&path),
                path,
            });
    }

    pub(crate) fn answer_overwrite(
        &mut self,
        answer: OverwriteAnswer,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let Some(question) = self.overwrite.question.take() else {
            return Ok(DispatchOutcome::Continue);
        };
        if answer == OverwriteAnswer::Cancel {
            self.overwrite = Overwrite::default();
            self.drop_queued_ex();
            self.status_message.show("Not written".to_owned());
            return Ok(DispatchOutcome::Continue);
        }
        if answer == OverwriteAnswer::Overwrite {
            if let Some(buf) = editor.buffer_mut(question.buffer) {
                buf.set_disk_stamp(question.found);
            }
            let result = match question.retry.clone() {
                Retry::Command(cmd) => self.run_ex_command(cmd, editor),
                Retry::ConfirmSave(cmd) => return self.save_then(cmd, editor),
            };
            self.note_changed(&result, question.retry, editor);
            // Only files the user already said not to write are left.
            if self.overwrite.question.is_none()
                && matches!(result, Err(ModalError::Io(IoError::ChangedOnDisk(_))))
            {
                self.status_message.show("Not written".to_owned());
                return Ok(DispatchOutcome::Continue);
            }
            return result;
        }
        self.overwrite.declined.insert(question.buffer);
        self.status_message.show("Not written".to_owned());
        self.note_changed(
            &Err(IoError::ChangedOnDisk(question.path).into()),
            question.retry,
            editor,
        );
        Ok(DispatchOutcome::Continue)
    }
}
