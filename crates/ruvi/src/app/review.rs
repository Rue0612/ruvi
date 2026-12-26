//! The plugin review in the event loop (decision 0031): its commands, the
//! questions before accepting a file whose changes were not all opened and
//! before applying files that can run on their own (decision 0038), and
//! `]c` / `[c` going on to the next or previous file.

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};

use super::dialog::{DialogOwner, DialogResolution};
use crate::external_plugins::review_runs::RunningFile;
use crate::external_plugins::{ReviewAt, ReviewCommand};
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
            pending_hunks,
        } => {
            let owner = DialogOwner::ReviewFinish(review);
            let dialog = finish_dialog(&files, pending_hunks);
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
            DialogChoice::new("Accept all", Some('a')),
            DialogChoice::new("Keep reviewing", Some('r')),
        ],
        KEEP_REVIEWING,
    )
    .select(KEEP_REVIEWING)
}

/// The question before applying a review that has undecided `pending_hunks`
/// (which will be rejected and discarded) and/or writes `files` that can run
/// on their own.
fn finish_dialog(files: &[RunningFile], pending_hunks: usize) -> DialogSnapshot {
    let mut body = Vec::new();
    if pending_hunks > 0 {
        let noun = if pending_hunks == 1 { "hunk" } else { "hunks" };
        body.push(format!(
            "{pending_hunks} pending {noun} will be rejected and discarded."
        ));
    }
    if !files.is_empty() {
        let what = if files.len() == 1 {
            "This file can run without you calling it:"
        } else {
            "These files can run without you calling them:"
        };
        body.push(what.to_owned());
        body.extend(files.iter().map(|f| format!("{} ({})", f.path, f.when)));
    }
    body.push("Apply the review?".to_owned());
    DialogSnapshot::new(
        FINISH_TITLE,
        body,
        vec![
            DialogChoice::new("Apply", Some('a')),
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
        let dialog = finish_dialog(&[file("build.rs"), file("macros/src/lib.rs")], 0);
        assert_eq!(dialog.body[1], "build.rs (runs at the next build)");
        assert_eq!(dialog.body[2], "macros/src/lib.rs (runs at the next build)");
        assert_eq!(dialog.selected, KEEP_REVIEWING);
        assert_eq!(dialog.cancel, KEEP_REVIEWING);
        assert_eq!(dialog.choices[APPLY].label, "Apply");
    }

    #[test]
    fn the_finish_question_warns_about_pending_hunks_and_defaults_to_keep_reviewing() {
        let one = finish_dialog(&[], 1);
        assert_eq!(
            one.body,
            vec![
                "1 pending hunk will be rejected and discarded.",
                "Apply the review?",
            ]
        );
        assert_eq!(one.selected, KEEP_REVIEWING);
        assert_eq!(one.cancel, KEEP_REVIEWING);

        let many = finish_dialog(&[], 3);
        assert_eq!(
            many.body[0],
            "3 pending hunks will be rejected and discarded."
        );
        assert_eq!(many.selected, KEEP_REVIEWING);
        assert_eq!(many.cancel, KEEP_REVIEWING);
    }

    #[test]
    fn the_finish_question_combines_pending_hunks_and_runnable_files() {
        let file = RunningFile {
            path: "build.rs".to_owned(),
            when: "runs at the next build",
        };
        let dialog = finish_dialog(&[file], 2);
        assert_eq!(
            dialog.body,
            vec![
                "2 pending hunks will be rejected and discarded.",
                "This file can run without you calling it:",
                "build.rs (runs at the next build)",
                "Apply the review?",
            ]
        );
        assert_eq!(dialog.selected, KEEP_REVIEWING);
        assert_eq!(dialog.cancel, KEEP_REVIEWING);
    }
}
