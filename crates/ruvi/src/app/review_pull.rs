//! A finished review that becomes a pull request (decision 0082): the
//! question that shows all that leaves the computer, and sending it without
//! stopping the editor.

use std::ops::Range;

use ruvi_core::overlays::DialogChoice;
use ruvi_core::pull_request::branch_for;
use ruvi_core::visible_text::cut_text;

use super::dialog::DialogResolution;
use crate::external_plugins::ReviewAt;
use crate::external_plugins::browser::open_page;
use crate::external_plugins::confirm::sanitize_line;
use crate::external_plugins::review_pull::{PullRequest, SendEnd};
use crate::*;

/// An answer to the question about a review that can become a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Send,
    Retitle,
    OnlyFiles,
    KeepReviewing,
}

/// The answers in order. A review that continues a pull request can't change
/// the user's files, which lack what it is made on.
const fn answers(pull: &PullRequest) -> &'static [Answer] {
    if pull.continued.is_some() {
        &[Answer::Send, Answer::Retitle, Answer::KeepReviewing]
    } else {
        &[
            Answer::Send,
            Answer::Retitle,
            Answer::OnlyFiles,
            Answer::KeepReviewing,
        ]
    }
}

/// Columns that a text of the plugin or the project gets in the question, so
/// that it has no row of its own.
const MAX_TEXT_COLS: usize = 48;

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
    Send(Box<PullRequest>),
    /// Type another title first.
    Retitle(String),
    Nothing,
}

/// The lines that say what leaves the computer and where it goes, and which
/// of them are the files. What Ruvi knows comes before what others wrote.
pub(super) fn describe(pull: &PullRequest) -> (Vec<String>, Range<usize>) {
    let to = &pull.to;
    let base = &to.base;
    let source = to.gets_from.as_ref();
    let source = source.map(|from| format!(" (this project gets its code from {from})"));
    let mut lines = vec![
        format!(
            "To: github.com/{}{}",
            to.repository,
            source.unwrap_or_default()
        ),
        match &pull.continued {
            None => format!("Branch: {} into {base}", branch_for(&pull.title)),
            Some(earlier) => format!(
                "Adds to: {} into {base} (if merged: a new branch)",
                earlier.branch
            ),
        },
    ];
    if let Some(identity) = &to.identity {
        let identity = short(identity);
        lines.push(format!("Commits as: {identity}, which this project says"));
    }
    lines.push(match pull.files.len() {
        1 => "1 file:".to_owned(),
        n => format!("{n} files:"),
    });
    let first = lines.len();
    lines.extend(pull.files.iter().cloned());
    let files = first..lines.len();
    match pull.waiting {
        0 => {}
        1 => lines.push("Left out: 1 change without an answer".to_owned()),
        n => lines.push(format!("Left out: {n} changes without an answer")),
    }
    lines.push(format!("Title: {}", short(&pull.title)));
    if !pull.body.is_empty() {
        lines.push("The plugin also wrote a description: GitHub's page shows it.".to_owned());
    }
    lines.push("A pull request leaves your files and your branch as they are.".to_owned());
    (lines, files)
}

/// The beginning of `text`, on a part of one row.
fn short(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    let text = sanitize_line(&words.join(" "));
    let mut rows = cut_text(&text, MAX_TEXT_COLS, 1).into_iter();
    let row = rows.next().unwrap_or_default();
    if rows.next().is_some() {
        format!("{row}…")
    } else {
        row
    }
}

pub(super) fn choices(pull: &PullRequest) -> Vec<DialogChoice> {
    let choice = |answer: &Answer| match answer {
        Answer::Send if pull.continued.is_some() => {
            DialogChoice::approve("Add to the pull request")
        }
        Answer::Send => DialogChoice::approve("Open a pull request"),
        Answer::Retitle => DialogChoice::new("Change its title first", Some('e')),
        Answer::OnlyFiles => DialogChoice::new("Only change my files", Some('f')),
        Answer::KeepReviewing => DialogChoice::new("Keep reviewing", Some('r')),
    };
    answers(pull).iter().map(choice).collect()
}

/// What `resolution` asks for `pull`.
pub(super) fn answer(pull: PullRequest, resolution: DialogResolution) -> Finish {
    let DialogResolution::Chosen(chosen) = resolution else {
        return Finish::Nothing;
    };
    match answers(&pull).get(chosen) {
        Some(Answer::Send) => Finish::Send(Box::new(pull)),
        Some(Answer::Retitle) => Finish::Retitle(pull.title),
        Some(Answer::OnlyFiles) => Finish::Files,
        Some(Answer::KeepReviewing) | None => Finish::Nothing,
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
        Err(why) => format!("The review stays open: {why}"),
        Ok(sent) => {
            let branch = &sent.branch;
            let page = end.pull.to.page(branch, &end.pull.title, &end.pull.body);
            let earlier = end.pull.continued.as_ref();
            let (done, next) = if earlier.is_some_and(|earlier| earlier.branch == *branch) {
                ("Added to", "Its page is in your browser")
            } else {
                ("Sent to", "Create the pull request in your browser")
            };
            // The review didn't show that code.
            let joined = match &*sent.joined {
                [] => String::new(),
                [file] => format!(" {} had newer code there: read it again.", short(file)),
                [file, more @ ..] => format!(
                    " {} and {} more had newer code there: read them again.",
                    short(file),
                    more.len()
                ),
            };
            match open_page(&page, &config.browser) {
                Ok(()) => format!("{done} {branch}.{joined} {next}"),
                Err(why) => format!("{done} {branch}.{joined} But {why}: {page}"),
            }
        }
    };
    modal.set_status_message(Some(message));
    true
}

#[cfg(test)]
#[path = "review_pull_tests.rs"]
mod tests;
