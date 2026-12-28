//! A rejection carries its reason (decision 0031): `<leader>hrh` and
//! `<leader>hrf` open the command line on `:reviewrejecthunk ` or
//! `:reviewrejectfile `, and the hunk or file is rejected only once the
//! user typed a reason. The reason stays with the hunk and reaches the
//! plugin in `review/resolved`; it never starts an agent turn.

use ruvi_core::editor::EditorState;
use ruvi_core::review::clean_reason;
use ruvi_modal::{CommandId, ModalEngine, UserCommand};

use super::host_ui::PluginUi;
use super::pull_read::READ;
use super::review_actions::{
    NO_HUNK, NO_REVIEW, REJECT_FILE, REJECT_FILE_BECAUSE, REJECT_HUNK_BECAUSE, ReviewCommand,
    SET_TITLE,
};

/// Ex command that rejects the hunk under the cursor with a reason.
const REJECT_HUNK_EX: &str = "reviewrejecthunk";
/// Ex command that rejects the file on screen with a reason.
const REJECT_FILE_EX: &str = "reviewrejectfile";
/// Ex command that names the pull request of the review.
const SET_TITLE_EX: &str = "reviewtitle";
/// Ex command that reads a pull request.
const READ_PULL_EX: &str = "pullrequest";
/// What the command line starts with for each, ready for the reason.
pub(super) const REJECT_HUNK_PREFILL: &str = "reviewrejecthunk ";
const REJECT_FILE_PREFILL: &str = "reviewrejectfile ";
/// Told when the reason is empty.
pub(super) const NEEDS_REASON: &str = "A rejection needs a reason: type it after the command";
/// Told when the file on screen has nothing to reject.
const NO_CHANGES: &str = "This file has no change to reject";

/// Adds `:reviewrejecthunk {reason}`, `:reviewrejectfile {reason}`,
/// `:reviewtitle {title}` and `:pullrequest {number} [base]`.
/// Called before the plugins add theirs, so no plugin can take the names.
pub(crate) fn register_review_commands(modal: &mut ModalEngine) {
    let commands = [
        (
            REJECT_HUNK_EX,
            REJECT_HUNK_BECAUSE,
            "Reject the change under the cursor, with a reason",
        ),
        (
            REJECT_FILE_EX,
            REJECT_FILE_BECAUSE,
            "Reject every change of the file, with a reason",
        ),
        (
            SET_TITLE_EX,
            SET_TITLE,
            "Name the pull request of the review, and finish it",
        ),
        (
            READ_PULL_EX,
            READ,
            "Read a pull request of this project on GitHub",
        ),
    ];
    for (name, id, desc) in commands {
        let _ = modal.register_user_command(name, UserCommand::new(CommandId::new(id), desc));
    }
}

impl PluginUi {
    /// A reject key: checks there is something to reject, then asks for
    /// the reason on the command line.
    pub(super) fn ask_reason(&self, id: &str, editor: &EditorState) -> ReviewCommand {
        let Some((session, view)) = self.reviews.here(editor) else {
            return ReviewCommand::Done(Some(NO_REVIEW.to_owned()));
        };
        if id == REJECT_FILE {
            let has_hunks = session
                .files
                .get(view.shown())
                .is_some_and(|f| !f.hunks.is_empty());
            if !has_hunks {
                return ReviewCommand::Done(Some(NO_CHANGES.to_owned()));
            }
            return ReviewCommand::AskReason {
                prefill: REJECT_FILE_PREFILL,
            };
        }
        if view.hunk_under_cursor(editor, session).is_none() {
            return ReviewCommand::Done(Some(NO_HUNK.to_owned()));
        }
        ReviewCommand::AskReason {
            prefill: REJECT_HUNK_PREFILL,
        }
    }

    /// `:reviewrejecthunk` / `:reviewrejectfile`: rejects the hunk under the
    /// cursor (or the file on screen) because of `typed`. Returns the
    /// message to show when nothing was rejected.
    pub(super) fn reject_because(
        &mut self,
        editor: &EditorState,
        review: u64,
        whole_file: bool,
        typed: &str,
    ) -> Option<String> {
        let Some(reason) = clean_reason(typed) else {
            return Some(NEEDS_REASON.to_owned());
        };
        let (session, view) = self.reviews.here(editor)?;
        let file = view.shown();
        let hunk = if whole_file {
            0
        } else {
            match view.hunk_under_cursor(editor, session) {
                Some((_, hunk)) => hunk,
                None => return Some(NO_HUNK.to_owned()),
            }
        };
        let session = self.reviews.store.get_mut(review)?;
        if !session.select(file, hunk) {
            return Some(NO_CHANGES.to_owned());
        }
        if whole_file {
            session.reject_file_because(&reason);
        } else if !session.reject_hunk_because(reason) {
            return Some(NO_HUNK.to_owned());
        }
        None
    }
}
