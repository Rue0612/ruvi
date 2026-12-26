//! The question about unsaved changes before a file closes or Ruvi quits.

use ruvi_core::buffer::Buffer;
use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_modal::{ConfirmChoice, ExCommand};

use super::dialog::{DialogOwner, DialogResolution};
use crate::*;

const TITLE: &str = "Save changes?";
/// What each answer does, in the order the question shows them. A file
/// without a name is not offered the first.
const ANSWERS: [ConfirmChoice; 3] = [
    ConfirmChoice::Save,
    ConfirmChoice::Discard,
    ConfirmChoice::Cancel,
];

/// The first answer is the one `<CR>` picks, or cancelling when nothing can be
/// saved.
fn dialog(text: String, can_save: bool) -> DialogSnapshot {
    let mut choices = vec![
        // No letter: a `d` typed too early must not lose the changes.
        DialogChoice::new("Close without saving", None),
        DialogChoice::new("Cancel", Some('c')),
    ];
    if can_save {
        choices.insert(0, DialogChoice::new("Save", Some('s')));
    }
    let cancel = choices.len() - 1;
    let first = if can_save { 0 } else { cancel };
    DialogSnapshot::new(TITLE, vec![text], choices, cancel).select(first)
}

/// The files the answer is about: the one that closes, or all the unsaved ones.
fn unsaved(editor: &EditorState, closing: Option<BufferId>) -> Vec<&Buffer> {
    let ids = editor.buffer_ids();
    ids.filter(|&id| closing.is_none_or(|closing| closing == id))
        .filter_map(|id| editor.buffer(id))
        .filter(|buf| buf.is_dirty())
        .collect()
}

fn text(files: &[&Buffer]) -> String {
    if files.len() > 1 {
        return format!("{} files have unsaved changes.", files.len());
    }
    let Some(path) = files.first().and_then(|buf| buf.path()) else {
        return "This file has no name. To keep it, cancel and use :w {file}.".to_owned();
    };
    let cwd = std::env::current_dir().ok();
    let shown = cwd.and_then(|cwd| path.strip_prefix(cwd).ok());
    format!("{} has unsaved changes.", shown.unwrap_or(path).display())
}

/// Opens the question the last command or click stopped at, if there is one.
/// While another dialog is open, it stays on the command line.
pub(crate) fn ask(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    if editor.confirm_prompt().is_none() {
        return;
    }
    let Some(closing) = modal.save_question().map(|question| question.closing) else {
        return;
    };
    let files = unsaved(editor, closing);
    let can_save = files.iter().all(|buf| buf.path().is_some());
    let question = dialog(text(&files), can_save);
    if services
        .dialog
        .open_host_question(editor, DialogOwner::SaveChanges { can_save }, question)
    {
        editor.set_confirm_prompt(None);
        modal.set_status_message(None);
    }
}

/// The command that carries the user's answer to the modal engine. `can_save`
/// says the question offered to save.
pub(crate) fn answer(resolution: DialogResolution, can_save: bool) -> Action {
    let choice = match resolution {
        DialogResolution::Chosen(index) => {
            let answers = &ANSWERS[usize::from(!can_save)..];
            answers.get(index).copied()
        }
        DialogResolution::Cancelled { .. } => None,
    };
    let choice = choice.unwrap_or(ConfirmChoice::Cancel);
    Action::RunEx(ExCommand::AnswerConfirm(choice))
}
