//! The one question about a review that can go to GitHub before it is read
//! (decision 0155).

use ruvi_core::overlays::{DialogChoice, DialogKind, DialogSnapshot};

use super::dialog::{DialogOwner, DialogResolution};
use super::review::Body;
use super::review_pull;
use crate::external_plugins::ReviewAt;
use crate::external_plugins::review_direct::Direct;
use crate::external_plugins::review_pull::PullRequest;
use crate::*;

const TITLE: &str = "Pull request";
/// Said first: it is what this question is about.
const UNREAD: &str = "You haven't read this code in Ruvi.";
const CHECKS: &str = "GitHub's checks can run it as soon as it arrives.";
/// Index of the answer that sends it.
const SEND: usize = 0;
/// Index of the answer that shows the review. The question starts on it.
const READ: usize = 1;

/// The review that the question is about, and what it would become.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    review: ReviewAt,
    pull: PullRequest,
}

/// Asks about the next review that a plugin wants to send unread, when a
/// question may open, or says why it has to be read. Returns whether the
/// screen changed.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    if !super::questions::may_open(editor, modal, services) {
        return false;
    }
    let Some(externals) = services.externals.as_mut() else {
        return false;
    };
    match externals.plugin_ui_mut().next_direct(editor) {
        None => return false,
        Some(Direct::Read(why)) => modal.set_status_message(Some(why)),
        Some(Direct::Ask(review, pull)) => {
            let question = question(&pull);
            let asked = Asked {
                review,
                pull: *pull,
            };
            // It opens by itself: a key meant for the code is not its answer.
            services.questions.opened(Instant::now());
            let owner = DialogOwner::ReviewDirect(Box::new(asked));
            services.dialog.open_host_question(editor, owner, question);
        }
    }
    true
}

/// What leaves, and that nobody read it. A stray `<CR>` only shows the review.
fn question(pull: &PullRequest) -> DialogSnapshot {
    let mut body = Body::default();
    body.say(format!("{UNREAD} {CHECKS}"));
    review_pull::describe(pull, None, &mut body);
    let send = if pull.adds_to().is_some() {
        "Add to the pull request"
    } else {
        "Open a pull request"
    };
    DialogSnapshot::new(
        TITLE,
        body.paragraphs,
        vec![
            DialogChoice::approve(send),
            DialogChoice::new("Read it first", Some('r')),
        ],
        READ,
    )
    .with_parts(body.parts)
    .select(READ)
    .of_kind(DialogKind::Caution)
}

/// Carries out the answer. A cancelled question leaves the review where it is.
pub(super) fn answer(
    asked: Asked,
    resolution: DialogResolution,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    match resolution {
        DialogResolution::Chosen(SEND) => {
            review_pull::send(asked.review, asked.pull, modal, services);
        }
        DialogResolution::Chosen(_) => {
            if let Some(externals) = services.externals.as_mut() {
                externals.plugin_ui_mut().show_review(asked.review, editor);
            }
        }
        DialogResolution::Cancelled { .. } => {}
    }
}

#[cfg(test)]
#[path = "review_direct_tests.rs"]
mod tests;
