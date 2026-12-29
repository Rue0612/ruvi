//! The question before a write replaces a file that changed on disk, and
//! what the app does about the buffers a command saved.

use ruvi_core::overlays::{DialogChoice, DialogKind, DialogSnapshot};
use ruvi_modal::{ExCommand, OverwriteAnswer};

use super::dialog::{DialogOwner, DialogResolution};
use crate::features::picker::Picker;
use crate::*;

const TITLE: &str = "File changed on disk";
/// Index of the answer that replaces the file.
const OVERWRITE: usize = 0;
/// Index of the answer that leaves this file, offered when others follow.
const SKIP: usize = 1;

/// Cancelling is the last answer, the default one and what `<Esc>` picks.
fn dialog(file: &str, more: bool) -> DialogSnapshot {
    let mut choices = vec![DialogChoice::new("Overwrite", Some('y'))];
    if more {
        choices.push(DialogChoice::new("Skip this file", Some('s')));
    }
    choices.push(DialogChoice::new("Cancel", Some('c')));
    let cancel = choices.len() - 1;
    DialogSnapshot::new(
        TITLE,
        vec![
            format!("{file} changed on disk since you read it."),
            "Writing it now loses that change.".to_owned(),
        ],
        choices,
        cancel,
    )
    .select(cancel)
    .of_kind(DialogKind::Danger)
}

/// Opens the question the last command stopped at, if there is one. It takes
/// the place of the command's error message, which stays if another dialog is
/// already open.
pub(crate) fn ask(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    let Some(path) = modal.overwrite_question() else {
        return;
    };
    let cwd = std::env::current_dir().ok();
    let shown = cwd.and_then(|cwd| path.strip_prefix(cwd).ok());
    let file = shown.unwrap_or(path).display().to_string();
    let question = dialog(&file, modal.overwrite_has_more(editor));
    if services
        .dialog
        .open_host_question(editor, DialogOwner::Overwrite, question)
    {
        modal.set_status_message(None);
    }
}

/// The command that carries the user's answer to the modal engine. `more`
/// says the question offered to skip the file.
pub(crate) fn answer(resolution: DialogResolution, more: bool) -> Action {
    let answer = match resolution {
        DialogResolution::Chosen(OVERWRITE) => OverwriteAnswer::Overwrite,
        DialogResolution::Chosen(SKIP) if more => OverwriteAnswer::Skip,
        _ => OverwriteAnswer::Cancel,
    };
    Action::RunEx(ExCommand::AnswerOverwrite(answer))
}

/// Asks what a click on a tab's close button stopped at, and runs the answer
/// the user gave since the last frame, like any command.
pub(crate) fn run_answer(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut TerminalFrontend,
    services: &mut RuntimeServices,
) -> Result<Option<i32>, UiError> {
    // An answer already given (by a key of the open tabs) is not asked for.
    if services.dialog.answered.is_none() {
        super::save_question::ask(editor, modal, services);
    }
    let actions: Vec<Action> = services.dialog.answered.take().into_iter().collect();
    let answered = !actions.is_empty();
    let done = execute_actions(actions, editor, modal, config, grid, frontend, services);
    if answered {
        super::open_list::refresh(editor, services);
    }
    if let Some(code) = done? {
        return Ok(Some(code));
    }
    super::context_menu::run(editor, modal, config, grid, frontend, services)
}

/// Tells the services about each buffer a command saved. `written` says the
/// command reported writing the active one, which may have had no change.
pub(crate) fn note_saved(
    dirty_before: &BTreeMap<BufferId, bool>,
    written: bool,
    editor: &EditorState,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) {
    // `:w other` makes a file no buffer holds, so every file list is stale.
    if written && let Some(picker) = services.plugins.get_mut::<Picker>() {
        picker.invalidate_all();
    }
    let active = editor.active_buffer_id();
    for id in editor.buffer_ids().collect::<Vec<_>>() {
        let clean_named = editor
            .buffer(id)
            .is_some_and(|b| !b.is_dirty() && b.path().is_some());
        if clean_named && (dirty_before.get(&id) == Some(&true) || (id == active && written)) {
            on_buffer_saved(id, editor, services, config);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `:w` over a file that changed, with the question on screen.
    fn asked(dir: &std::path::Path) -> (EditorState, ModalEngine, RuntimeServices) {
        let path = dir.join("notes.txt");
        std::fs::write(&path, "mine\n").unwrap();
        let mut editor = EditorState::new();
        editor.open_file(&path).unwrap();
        std::fs::write(&path, "theirs\n").unwrap();
        let mut modal = ModalEngine::new();
        let _ = modal.execute_action(Action::RunEx(ExCommand::Write(None)), &mut editor);
        let mut services = RuntimeServices::bare(PluginHost::new());
        ask(&mut editor, &mut modal, &mut services);
        app::dialog::draw_for_test(&mut editor);
        (editor, modal, services)
    }

    #[test]
    fn only_choosing_overwrite_writes_and_esc_cancels() {
        let dir = tempfile::tempdir().unwrap();
        let answers = [
            (ModalKeyCode::Char('y'), OverwriteAnswer::Overwrite),
            (ModalKeyCode::Char('c'), OverwriteAnswer::Cancel),
            (ModalKeyCode::Enter, OverwriteAnswer::Cancel),
            (ModalKeyCode::Esc, OverwriteAnswer::Cancel),
        ];
        for (code, expected) in answers {
            let (mut editor, mut modal, mut services) = asked(dir.path());
            let shown = editor.dialog().expect("the question is open");
            assert_eq!(shown.title, TITLE);
            let key = KeyPress::new(code, ModalKeyModifiers::default());
            let input = app::dialog::input_for_key(key).unwrap();
            let mut config = RuviConfig::default();
            app::dialog::feed(
                input,
                &mut editor,
                &mut modal,
                &mut config,
                &mut services,
                None,
            );
            assert_eq!(
                services.dialog.answered.take(),
                Some(Action::RunEx(ExCommand::AnswerOverwrite(expected))),
            );
        }
    }
}
