//! The question before the notes on a pull request go to GitHub as a comment
//! (decision 0162). It shows all that is sent.

use ruvi_core::overlays::{DialogChoice, DialogSnapshot};

use super::dialog::{DialogOwner, DialogResolution};
use super::review::Body;
use crate::external_plugins::pull_comment::CommentWay;
use crate::external_plugins::pull_read::ReadingEnd;
use crate::*;

/// The answers, by position.
const SEND: usize = 0;
const BACK: usize = 1;
const ONLY_A_COMMENT: &str = "It is only a comment: it approves nothing and merges nothing. Everyone who can see the pull request can read it.";

/// Asks whether the notes of `end` go to GitHub.
pub(super) fn ask(end: ReadingEnd, editor: &mut EditorState, services: &mut RuntimeServices) {
    let Some(dialog) = question(&end) else {
        return;
    };
    let owner = DialogOwner::ReadingComment(Box::new(end));
    // The end of the reading just closed, so nothing else is open.
    let _ = services.dialog.open_host_question(editor, owner, dialog);
}

fn question(end: &ReadingEnd) -> Option<DialogSnapshot> {
    let CommentWay::Plugin(plugin) = &end.comment_way else {
        return None;
    };
    let mut body = Body::default();
    body.say(format!(
        "To: github.com/{}, #{}",
        end.repository, end.number
    ));
    body.say(format!("Sent by: {plugin}"));
    body.say("The comment:");
    let comment = end.comment();
    let lines = comment.lines().filter(|line| !line.trim().is_empty());
    body.list(lines.map(str::to_owned));
    body.say(ONLY_A_COMMENT);
    let choices = vec![
        DialogChoice::approve("Send the comment"),
        DialogChoice::new("Back to your notes", Some('b')),
    ];
    let title = format!("Comment on #{}", end.number);
    Some(
        DialogSnapshot::new(title, body.paragraphs, choices, BACK)
            .with_parts(body.parts)
            .select(BACK),
    )
}

/// Does what the user answered. The reading stays open.
pub(super) fn answer(
    end: ReadingEnd,
    resolution: DialogResolution,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    match resolution {
        DialogResolution::Chosen(SEND) => {
            let Some(externals) = services.externals.as_mut() else {
                return;
            };
            let said = externals.plugin_ui_mut().reviews.send_notes(&end);
            modal.set_status_message(said);
        }
        DialogResolution::Chosen(_) => {
            let end = ReadingEnd {
                after_last: false,
                ..end
            };
            let _ = super::pull_read::show_end(end, editor, services);
        }
        DialogResolution::Cancelled { .. } => {}
    }
}

#[cfg(test)]
#[path = "pull_comment_tests.rs"]
mod tests;
