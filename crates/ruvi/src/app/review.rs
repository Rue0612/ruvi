//! The plugin review in the event loop (decision 0031): its commands, the
//! questions before accepting a file whose changes were not all opened and
//! before applying files that can run on their own (decision 0038), and
//! `]c` / `[c` going on to the next or previous file.

use std::fmt::Write as _;

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};

use super::dialog::{DialogOwner, DialogResolution};
use crate::external_plugins::review_runs::RunningFile;
use crate::external_plugins::{ReviewAt, ReviewCommand, Tally};
use crate::*;

/// Title of the question before accepting a whole file.
const ACCEPT_FILE_TITLE: &str = "Accept file";
/// Index of "Accept all" among the answers.
const ACCEPT_ALL: usize = 0;
/// Index of "Cancel" among the answers; cancelling the dialog picks it.
const KEEP_REVIEWING: usize = 1;
/// Title of the question before applying a review.
const FINISH_TITLE: &str = "Finish review";
/// Index of "Apply" among the answers; the other is [`KEEP_REVIEWING`].
const APPLY: usize = 0;
/// Told when a question can't open because another one is on the screen.
const OTHER_QUESTION: &str = "Answer the open question first";

/// The file a pending "accept file" question is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AcceptFileTarget {
    pub(crate) review: ReviewAt,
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
    // What an earlier answer said is no longer about what is on the screen.
    modal.set_status_message(None);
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
            let owner = DialogOwner::ReviewAcceptFile(target);
            if !services.dialog.open_host_question(editor, owner, dialog) {
                modal.set_status_message(Some(OTHER_QUESTION.to_owned()));
            }
        }
        ReviewCommand::ConfirmFinish {
            review,
            files,
            after_last,
        } => {
            let owner = DialogOwner::ReviewFinish(review);
            let dialog = finish_dialog(&files, after_last);
            if services.dialog.is_open() {
                modal.set_status_message(Some(OTHER_QUESTION.to_owned()));
                return;
            }
            if after_last.is_some() {
                // It opens by itself: a key meant for the code is not its answer.
                services.questions.opened(Instant::now());
            }
            if !services.dialog.open_host_question(editor, owner, dialog) {
                modal.set_status_message(Some(OTHER_QUESTION.to_owned()));
            }
        }
    }
}

/// The question before accepting every change of `path`, of which
/// `unopened` were never under the cursor.
fn accept_file_dialog(path: &str, unopened: usize) -> DialogSnapshot {
    let changes = if unopened == 1 { "change" } else { "changes" };
    DialogSnapshot::new(
        ACCEPT_FILE_TITLE,
        vec![
            format!("{path} has {unopened} {changes} you have not opened."),
            "Accept every change of this file anyway?".to_owned(),
        ],
        vec![
            DialogChoice::approve("Accept all"),
            DialogChoice::new("Keep reviewing", Some('r')),
        ],
        KEEP_REVIEWING,
    )
    .select(KEEP_REVIEWING)
}

/// What a review's answers were, in words.
fn answers(tally: Tally) -> String {
    let mut text = format!("{} accepted, {} rejected", tally.accepted, tally.rejected);
    if tally.pending > 0 {
        let _ = write!(text, ", {} not answered", tally.pending);
    }
    text + "."
}

/// The question before applying a review that writes `files`, which can run
/// on their own. After the last answer it says what was answered.
fn finish_dialog(files: &[RunningFile], after_last: Option<Tally>) -> DialogSnapshot {
    let mut body = Vec::from_iter(after_last.map(answers));
    match files.len() {
        0 => {}
        1 => body.push("This file can run without you calling it:".to_owned()),
        _ => body.push("These files can run without you calling them:".to_owned()),
    }
    body.extend(files.iter().map(|f| format!("{} ({})", f.path, f.when)));
    body.push("Apply the review?".to_owned());
    DialogSnapshot::new(
        FINISH_TITLE,
        body,
        vec![
            DialogChoice::approve("Apply"),
            DialogChoice::new("Keep reviewing", Some('r')),
        ],
        KEEP_REVIEWING,
    )
    .select(KEEP_REVIEWING)
}

/// Carries out the answer to the question before applying `review`.
pub(crate) fn answer_finish(
    review: ReviewAt,
    resolution: DialogResolution,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    if resolution == DialogResolution::Chosen(APPLY)
        && let Some(externals) = services.externals.as_mut()
        && let Some(refused) = externals.plugin_ui_mut().confirm_finish(review, editor)
    {
        modal.set_status_message(Some(refused));
    }
}

/// Carries out the answer to the "accept file" question.
pub(crate) fn answer_accept_file(
    target: AcceptFileTarget,
    resolution: DialogResolution,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    if resolution == DialogResolution::Chosen(ACCEPT_ALL)
        && let Some(externals) = services.externals.as_mut()
        && let Some(refused) = externals
            .plugin_ui_mut()
            .accept_review_file(target.review, target.file)
    {
        modal.set_status_message(Some(refused));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The question names each file and starts on the answer that applies
    /// nothing, so a stray `<CR>` is harmless.
    #[test]
    fn the_finish_question_names_the_files_and_starts_on_keep_reviewing() {
        let file = |path: &str| RunningFile {
            path: path.to_owned(),
            when: "runs at the next build",
        };
        let dialog = finish_dialog(&[file("build.rs"), file("macros/src/lib.rs")], None);
        assert_eq!(dialog.body[1], "build.rs (runs at the next build)");
        assert_eq!(dialog.body[2], "macros/src/lib.rs (runs at the next build)");
        assert_eq!(dialog.selected, KEEP_REVIEWING);
        assert_eq!(dialog.cancel, KEEP_REVIEWING);
        assert_eq!(dialog.choices[APPLY].label, "Apply");
    }

    /// After the last answer the question says what was answered, still
    /// names what runs, and still starts on the answer that applies nothing.
    #[test]
    fn the_question_after_the_last_answer_keeps_the_warning() {
        let tally = Tally {
            accepted: 2,
            rejected: 1,
            pending: 0,
        };
        let build = RunningFile {
            path: "build.rs".to_owned(),
            when: "runs at the next build",
        };
        let dialog = finish_dialog(&[build], Some(tally));
        assert_eq!(dialog.body[0], "2 accepted, 1 rejected.");
        assert_eq!(dialog.body[2], "build.rs (runs at the next build)");
        assert_eq!(dialog.selected, KEEP_REVIEWING);
        let plain = finish_dialog(&[], Some(tally));
        assert_eq!(plain.body, ["2 accepted, 1 rejected.", "Apply the review?"]);
    }
}
