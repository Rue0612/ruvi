//! The plugin review in the event loop (decision 0031): its commands, the
//! question before accepting a file whose changes were not all opened, and
//! `]c` / `[c` going on to the next or previous file.

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};

use super::dialog::DialogResolution;
use crate::external_plugins::ReviewCommand;
use crate::*;

/// Title of the question before accepting a whole file.
const ACCEPT_FILE_TITLE: &str = "Accept file";
/// Index of "Accept all" among the answers.
const ACCEPT_ALL: usize = 0;
/// Index of "Cancel" among the answers; cancelling the dialog picks it.
const KEEP_REVIEWING: usize = 1;

/// The file a pending "accept file" question is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AcceptFileTarget {
    pub(crate) review: u64,
    pub(crate) file: usize,
}

/// Runs review command `cmd` on the review in the active tab.
pub(crate) fn run_command(
    cmd: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    let args = modal.take_custom_args();
    match externals.plugin_ui_mut().review_command(cmd, &args, editor) {
        ReviewCommand::Done(message) => {
            if message.is_some() {
                modal.set_status_message(message);
            }
        }
        ReviewCommand::AskReason { prefill } => {
            let typed = prefill.chars().map(Action::CommandInput);
            for action in std::iter::once(Action::EnterCommand).chain(typed) {
                let _ = modal.execute_action(action, editor);
            }
        }
        ReviewCommand::ConfirmAcceptFile {
            review,
            file,
            path,
            unopened,
        } => {
            let target = AcceptFileTarget { review, file };
            let dialog = accept_file_dialog(&path, unopened);
            if !services
                .dialog
                .open_review_accept_file(editor, target, dialog)
            {
                modal.set_status_message(Some("Answer the open question first".to_owned()));
            }
        }
    }
}

/// The question before accepting every change of `path`, of which
/// `unopened` were never under the cursor.
fn accept_file_dialog(path: &str, unopened: usize) -> DialogSnapshot {
    let changes = if unopened == 1 { "change" } else { "changes" };
    DialogSnapshot {
        title: ACCEPT_FILE_TITLE.to_owned(),
        body: vec![
            format!("{path} has {unopened} {changes} you have not opened."),
            "Accept every change of this file anyway?".to_owned(),
        ],
        choices: vec![
            DialogChoice::new("Accept all", Some('a')),
            DialogChoice::new("Keep reviewing", Some('r')),
        ],
        selected: KEEP_REVIEWING,
        cancel: KEEP_REVIEWING,
    }
}

/// Carries out the answer to the "accept file" question.
pub(crate) fn answer_accept_file(
    target: AcceptFileTarget,
    resolution: DialogResolution,
    services: &mut RuntimeServices,
) {
    if resolution == DialogResolution::Chosen(ACCEPT_ALL)
        && let Some(externals) = services.externals.as_mut()
    {
        externals
            .plugin_ui_mut()
            .accept_review_file(target.review, target.file);
    }
}

/// After `]c` / `[c`: when the cursor did not move in a review tab, the
/// file has no further change that way, so the review goes on to the next
/// or previous file. `before` is the window and cursor before the jump.
pub(crate) fn after_diff_jump(
    before: (WindowId, CharIdx),
    forward: bool,
    editor: &mut EditorState,
    services: &mut RuntimeServices,
) {
    if (editor.active_window().id, editor.cursor()) != before {
        return;
    }
    if let Some(externals) = services.externals.as_mut() {
        let _ = externals.plugin_ui_mut().review_step_file(editor, forward);
    }
}
