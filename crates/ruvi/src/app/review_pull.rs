//! A finished review that becomes a pull request (decision 0122): the
//! question that shows all that leaves the computer, and sending it without
//! stopping the editor.

use ruvi_core::overlays::{BLANK_PATTERN, DialogChoice};
use ruvi_core::pull_request::{Identity, Standing, branch_for};

use super::dialog::DialogResolution;
use super::review::Body;
use crate::external_plugins::ReviewAt;
use crate::external_plugins::browser;
use crate::external_plugins::review_opener::OpenedBy;
use crate::external_plugins::review_pull::{PullRequest, SendEnd};
use crate::*;

/// Said of an earlier pull request that gets nothing more.
const MERGED: &str = "The earlier pull request was merged, so this is a new one.";
const CLOSED: &str =
    "The earlier pull request was closed. This is a new one, with its changes too.";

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

/// Adds to `body` what leaves the computer and where it goes. What Ruvi knows
/// comes before what others wrote, which is whole and in lists: a row of it
/// can't look like one of Ruvi's.
pub(super) fn describe(pull: &PullRequest, body: &mut Body) {
    let to = &pull.to;
    let base = &to.base;
    let source = to.gets_from.as_ref();
    let source = source.map(|from| format!(" (this project gets its code from {from})"));
    let source = source.unwrap_or_default();
    body.say(format!("To: github.com/{}{source}", to.repository));
    body.say(match pull.adds_to() {
        None => format!("Branch: {} into {base}", branch_for(&pull.title)),
        Some(earlier) => format!(
            "Adds to: {} into {base} (if merged: a new branch)",
            earlier.branch
        ),
    });
    match pull.continued.as_ref().map(|earlier| earlier.standing) {
        Some(Standing::Merged) => body.say(MERGED),
        Some(Standing::Closed) => body.say(CLOSED),
        Some(Standing::Open) | None => {}
    }
    match &pull.opened_by {
        OpenedBy::User => {}
        OpenedBy::Plugin(plugin) => body.say(format!("Opened by: {plugin}")),
        OpenedBy::AnyOf(plugins) => {
            body.say("Opened by: you, on GitHub's page. More than one plugin could:");
            body.list(plugins.iter().cloned());
        }
    }
    if pull.brings_newest {
        body.say(format!(
            "Brings the newest code of {base} into that branch."
        ));
    }
    if let Some(Identity { name, email }) = &to.identity {
        body.say("Commits as, which this project says:");
        body.list([email.clone(), name.clone()]);
    }
    let is_deleted = |file: &&String| pull.deleted.contains(file);
    let (deleted, written): (Vec<_>, Vec<_>) = pull.files.iter().partition(is_deleted);
    for (does, files) in [("", written), ("Deletes ", deleted)] {
        match files.len() {
            0 => continue,
            1 => body.say(format!("{does}1 file:")),
            n => body.say(format!("{does}{n} files:")),
        }
        body.list(files.into_iter().cloned());
    }
    body.say("Title:");
    body.list([pull.title.clone()]);
    describe_text(pull, body);
    body.say("A pull request leaves your files and your branch as they are.");
}

/// Adds the description to `body`: whole when nobody shows it again before it
/// is on GitHub.
fn describe_text(pull: &PullRequest, body: &mut Body) {
    if pull.body.is_empty() {
        return;
    }
    if !matches!(pull.opened_by, OpenedBy::Plugin(_)) {
        body.say("The plugin also wrote a description: GitHub's page shows it.");
        return;
    }
    body.say(if pull.adds_to().is_some() {
        "Description, if it opens a new one:"
    } else {
        "Description:"
    });
    body.list(with_single_gaps(&pull.body));
}

/// The lines of `text`, where any run of blank ones is one empty line between
/// two others.
fn with_single_gaps(text: &str) -> Vec<String> {
    let is_blank = |line: &str| {
        line.chars()
            .all(|c| c.is_whitespace() || c == BLANK_PATTERN)
    };
    let mut lines: Vec<String> = Vec::new();
    let mut gap = false;
    for line in text.lines() {
        if is_blank(line) {
            gap = !lines.is_empty();
            continue;
        }
        if std::mem::take(&mut gap) {
            lines.push(String::new());
        }
        lines.push(line.to_owned());
    }
    lines
}

pub(super) fn choices(pull: &PullRequest) -> Vec<DialogChoice> {
    let choice = |answer: &Answer| match answer {
        Answer::Send if pull.adds_to().is_some() => {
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

/// Ends a review that arrived, and opens GitHub's page for its pull request
/// unless a plugin opens it.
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
            let said = end.said(sent);
            if let OpenedBy::Plugin(plugin) = &end.pull.opened_by {
                // Its answer comes with what the plugins did.
                format!("{said} {plugin} opens the pull request…")
            } else {
                let page = (end.pull.to).page(&sent.branch, &end.pull.title, &end.pull.body);
                let next = if end.is_added(sent) {
                    "Its page is in your browser"
                } else {
                    "Create the pull request in your browser"
                };
                match browser::start(&page, &config.browser) {
                    Ok(()) => format!("{said} {next}"),
                    Err(why) => format!("{said} But {why}: {page}"),
                }
            }
        }
    };
    modal.set_status_message(Some(message));
    true
}

#[cfg(test)]
#[path = "review_pull_tests.rs"]
mod tests;
