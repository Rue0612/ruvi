//! A finished review that becomes a pull request (decision 0078): the
//! question that shows all that leaves the computer, and sending it without
//! stopping the editor.

use ruvi_core::overlays::DialogChoice;
use ruvi_core::pull_request::branch_for;

use super::dialog::DialogResolution;
use crate::external_plugins::ReviewAt;
use crate::external_plugins::browser::open_page;
use crate::external_plugins::review_pull::{PullRequest, SendEnd};
use crate::*;

/// Index of each answer, when the review can become a pull request.
pub(super) const SEND: usize = 0;
const RETITLE: usize = 1;
const ONLY_FILES: usize = 2;
pub(super) const KEEP_REVIEWING: usize = 3;
/// Files that the question names before it counts the rest.
const MAX_FILES: usize = 6;

/// The review that a question is about, and what it can become.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FinishTarget {
    pub(crate) review: ReviewAt,
    pub(crate) pull: Option<Box<PullRequest>>,
}

/// What an answer asks for.
pub(super) enum Finish {
    /// Write the accepted code to the user's files.
    Files,
    /// Send it to GitHub.
    Send(PullRequest),
    /// Type another title first.
    Retitle(String),
    Nothing,
}

/// The lines that say what leaves the computer, and where it goes.
pub(super) fn describe(pull: &PullRequest) -> Vec<String> {
    let mut files: Vec<_> = pull.files.iter().take(MAX_FILES).cloned().collect();
    if pull.files.len() > files.len() {
        files.push(format!("{} more", pull.files.len() - files.len()));
    }
    let mut lines = vec![
        format!("Pull request: {}", pull.title),
        format!("Branch: {} into {}", branch_for(&pull.title), pull.to.base),
        format!("To: github.com/{}", pull.to.repository),
        format!("Files: {}", files.join(", ")),
    ];
    match pull.waiting {
        0 => {}
        1 => lines.push("Left out: 1 change without an answer".to_owned()),
        n => lines.push(format!("Left out: {n} changes without an answer")),
    }
    lines.push("A pull request leaves your files and your branch as they are.".to_owned());
    lines
}

pub(super) fn choices() -> Vec<DialogChoice> {
    vec![
        DialogChoice::approve("Open a pull request"),
        DialogChoice::new("Change its title first", Some('e')),
        DialogChoice::new("Only change my files", Some('f')),
        DialogChoice::new("Keep reviewing", Some('r')),
    ]
}

/// What `resolution` asks for `pull`.
pub(super) fn answer(pull: PullRequest, resolution: DialogResolution) -> Finish {
    match resolution {
        DialogResolution::Chosen(SEND) => Finish::Send(pull),
        DialogResolution::Chosen(RETITLE) => Finish::Retitle(pull.title),
        DialogResolution::Chosen(ONLY_FILES) => Finish::Files,
        _ => Finish::Nothing,
    }
}

/// Sends `review` as `pull` in the background; [`ended`] gets how it went.
pub(super) fn send(
    review: ReviewAt,
    pull: PullRequest,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    let sending = match externals.plugin_ui_mut().start_sending(review, pull) {
        Ok(sending) => sending,
        Err(why) => {
            modal.set_status_message(Some(why));
            return;
        }
    };
    let to = &sending.pull.to.repository;
    modal.set_status_message(Some(format!("Sending the review to github.com/{to}…")));
    let events = services.event_tx.clone();
    std::thread::spawn(move || {
        // It fails only when Ruvi is closing.
        let _ = events.send(AppEvent::ReviewSent(Box::new(sending.run())));
    });
}

/// Ends a review that arrived, and opens GitHub's page for its pull request.
/// One that didn't arrive stays open. Returns that the screen changed.
pub(crate) fn ended(
    end: &SendEnd,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) -> bool {
    if let Some(externals) = services.externals.as_mut() {
        externals.plugin_ui_mut().sending_ended(end, editor);
    }
    let message = match &end.result {
        Err(why) => format!("Not sent, the review stays open: {why}"),
        Ok(sent) => {
            let page = end.pull.to.page(&sent.branch, &end.pull.title);
            match open_page(&page, &config.browser) {
                Ok(()) => format!(
                    "Sent to {}. Create the pull request in your browser",
                    sent.branch
                ),
                Err(why) => format!("Sent to {}, but {why}: {page}", sent.branch),
            }
        }
    };
    modal.set_status_message(Some(message));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_answer_does_what_it_says() {
        // The numbers above are places in the list.
        let labels: Vec<_> = choices().into_iter().map(|c| c.label).collect();
        assert_eq!(labels[SEND], "Open a pull request");
        assert_eq!(labels[RETITLE], "Change its title first");
        assert_eq!(labels[ONLY_FILES], "Only change my files");
        assert_eq!(labels[KEEP_REVIEWING], "Keep reviewing");
        assert!(choices()[SEND].approve);
    }
}
