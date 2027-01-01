//! The question about unsaved changes before a file closes or Ruvi quits.

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_core::project::shown_from_cwd;
use ruvi_modal::{ConfirmChoice, ExCommand};

use super::dialog::{DialogOwner, DialogResolution};
use crate::*;

const TITLE: &str = "Save changes?";
/// A file without a name, in a list of them.
const NO_NAME: &str = "[No Name]";
/// What each answer does, in the order the question shows them. A file
/// without a name is not offered the first.
const ANSWERS: [ConfirmChoice; 3] = [
    ConfirmChoice::Save,
    ConfirmChoice::Discard,
    ConfirmChoice::Cancel,
];

/// The first answer is the one `<CR>` picks, or cancelling when nothing can be
/// saved.
fn dialog(text: Vec<String>, can_save: bool) -> DialogSnapshot {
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
    DialogSnapshot::new(TITLE, text, choices, cancel).select(first)
}

/// What the question is about: a file's path, short when it is under the
/// folder, or the name of a text that saving gives back to its owner. `None`
/// for a file without a name, which has nowhere to go.
fn place(id: BufferId, editor: &EditorState) -> Option<String> {
    let path = editor.buffer(id)?.path();
    let path = path.map(|path| shown_from_cwd(path).display().to_string());
    path.or_else(|| {
        let name = editor.unsaved_name(id)?;
        editor.is_returned_draft(id).then(|| name.to_owned())
    })
}

/// The paragraphs of the question. Several files are all named, so the answer
/// is not given blind.
fn text(files: &[Option<String>]) -> Vec<String> {
    let nameless = files.iter().any(Option::is_none);
    if let [file] = files {
        return vec![file.as_ref().map_or_else(
            || "This file has no name. To keep it, cancel and use :w {file}.".to_owned(),
            |name| format!("{name} has unsaved changes."),
        )];
    }
    let mut text = vec![format!("{} files have unsaved changes:", files.len())];
    let name = |file: &Option<String>| file.as_deref().unwrap_or(NO_NAME).to_owned();
    text.push(files.iter().map(name).collect::<Vec<_>>().join(", "));
    if nameless {
        text.push("To keep one with no name, cancel and use :w {file}.".to_owned());
    }
    text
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
    if modal.save_question().is_none() {
        return;
    }
    let ids = modal.save_question_files(editor);
    let files: Vec<_> = ids.iter().map(|&id| place(id, editor)).collect();
    let can_save = files.iter().all(Option::is_some);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_files_are_named_and_the_nameless_one_has_a_way_out() {
        let mut editor = EditorState::new();
        editor.open_text("a", Some("/nowhere/main.rs".into()));
        editor.open_text("b", None);
        let ids = editor.buffer_ids();
        let files: Vec<_> = ids
            .filter(|&id| editor.buffer(id).is_some_and(|buf| buf.len_bytes() > 0))
            .map(|id| place(id, &editor))
            .collect();
        assert_eq!(
            text(&files),
            [
                "2 files have unsaved changes:",
                "/nowhere/main.rs, [No Name]",
                "To keep one with no name, cancel and use :w {file}.",
            ]
        );
    }
}
