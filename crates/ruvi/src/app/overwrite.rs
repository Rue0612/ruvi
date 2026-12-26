//! The question before a write replaces a file that changed on disk, and
//! what the app does about the buffers a command saved.

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_modal::ExCommand;

use super::dialog::{DialogOwner, DialogResolution};
use crate::*;

const TITLE: &str = "File changed on disk";
/// Index of the answer that replaces the file.
const OVERWRITE: usize = 0;
/// Index of the answer that leaves it, also the default and the cancel one.
const KEEP: usize = 1;

fn dialog(file: &str) -> DialogSnapshot {
    DialogSnapshot::new(
        TITLE,
        vec![
            format!("{file} changed on disk since you read it."),
            "Writing it now loses that change.".to_owned(),
        ],
        vec![
            DialogChoice::new("Overwrite", Some('y')),
            DialogChoice::new("Don't write", Some('n')),
        ],
        KEEP,
    )
    .select(KEEP)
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
    let question = dialog(&file);
    if services
        .dialog
        .open_host_question(editor, DialogOwner::Overwrite, question)
    {
        modal.set_status_message(None);
    }
}

/// The command that carries the user's answer to the modal engine.
pub(crate) fn answer(resolution: DialogResolution) -> Action {
    let yes = resolution == DialogResolution::Chosen(OVERWRITE);
    Action::RunEx(ExCommand::AnswerOverwrite(yes))
}

/// Runs the answer the user gave since the last frame, like any command.
pub(crate) fn run_answer(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut CrosstermFrontend,
    services: &mut RuntimeServices,
) -> Result<Option<i32>, UiError> {
    let actions = services.dialog.answered.take().into_iter().collect();
    execute_actions(actions, editor, modal, config, grid, frontend, services)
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
    fn only_choosing_overwrite_answers_yes() {
        let dir = tempfile::tempdir().unwrap();
        let answers = [
            (ModalKeyCode::Char('y'), true),
            (ModalKeyCode::Char('n'), false),
            (ModalKeyCode::Enter, false),
            (ModalKeyCode::Esc, false),
        ];
        for (code, yes) in answers {
            let (mut editor, mut modal, mut services) = asked(dir.path());
            let shown = editor.dialog().expect("the question is open");
            assert_eq!(shown.title, TITLE);
            let input =
                app::dialog::input_for_key(KeyPress::new(code, ModalKeyModifiers::default()))
                    .unwrap();
            let mut config = RuviConfig::default();
            app::dialog::feed(input, &mut editor, &mut modal, &mut config, &mut services);
            assert_eq!(
                services.dialog.answered.take(),
                Some(Action::RunEx(ExCommand::AnswerOverwrite(yes))),
            );
        }
    }
}
