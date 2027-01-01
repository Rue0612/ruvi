//! A finished review that becomes a pull request (decision 0122): the
//! question that shows all that leaves the computer, and sending it without
//! stopping the editor.

use ruvi_core::overlays::{BLANK_PATTERN, DialogChoice, DialogLook};
use ruvi_core::pull_request::{Identity, Standing, branch_for};

use super::dialog::DialogResolution;
use super::review::Body;
use crate::external_plugins::ReviewAt;
use crate::external_plugins::browser;
use crate::external_plugins::review_destination::DestinationFound;
use crate::external_plugins::review_opener::OpenedBy;
use crate::external_plugins::review_pull::{PullRequest, SendEnd};
use crate::*;

/// Said of an earlier pull request that gets nothing more.
const MERGED: &str = "The earlier pull request was merged, so this is a new one.";
const CLOSED: &str =
    "The earlier pull request was closed. This is a new one, with its changes too.";

/// Said of a text that may describe what is not in the review any more.
const OLDER_TEXT: &str = "You wrote this text before the review changed. Read it again.";

/// An answer to the question about a review that can become a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Send,
    Edit,
    OnlyFiles,
    KeepReviewing,
}

/// The answers in order. A review that continues a pull request can't change
/// the user's files, which lack what it is made on.
const fn answers(pull: &PullRequest) -> &'static [Answer] {
    if pull.continued.is_some() {
        &[Answer::Send, Answer::Edit, Answer::KeepReviewing]
    } else {
        &[
            Answer::Send,
            Answer::Edit,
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
    /// Edit its title and its description first.
    Edit,
    Nothing,
}

/// Adds to `body` what leaves the computer and where it goes, after what was
/// `answered` in the review. What Ruvi knows comes before what others wrote,
/// which is whole and in parts: a row of it can't look like one of Ruvi's.
pub(super) fn describe(pull: &PullRequest, answered: Option<String>, body: &mut Body) {
    let to = &pull.to;
    let base = &to.base;
    let mut facts: Vec<_> = answered
        .map(|it| format!("Review: {it}"))
        .into_iter()
        .collect();
    facts.push(format!("To: github.com/{}", to.repository));
    facts.push(match pull.adds_to() {
        None => format!("Branch: {} into {base}", branch_for(&pull.title)),
        Some(earlier) => format!("Adds to: {} into {base}", earlier.branch),
    });
    if pull.adds_to().is_some() {
        facts.push(format!("Commit: {}", pull.title));
    }
    if let OpenedBy::Plugin(plugin) = &pull.opened_by {
        facts.push(format!("Opened by: {plugin}"));
    }
    let is_deleted = |file: &&String| pull.deleted.contains(file);
    let (deleted, written): (Vec<_>, Vec<_>) = pull.files.iter().partition(is_deleted);
    facts.extend(named_files(written, "file", "files"));
    facts.extend(named_files(deleted, "deleted", "deleted"));
    body.part(DialogLook::Facts, facts);
    say_what_is_unusual(pull, body);
    body.say(if pull.adds_to().is_some() {
        "If the earlier one is merged first, a new one opens:"
    } else {
        "What GitHub will show:"
    });
    let mut page = vec![pull.title.clone()];
    // Whole when nobody shows it again before it is on GitHub.
    let whole = matches!(pull.opened_by, OpenedBy::Plugin(_));
    if whole && !pull.body.is_empty() {
        page.push(String::new());
        page.extend(with_single_gaps(&pull.body));
    }
    body.part(DialogLook::Page, page);
    if pull.text_is_older {
        body.say(OLDER_TEXT);
    }
    if !whole && !pull.body.is_empty() {
        body.say("It has a description too: GitHub's page shows it.");
    }
    body.say("A pull request leaves your files and your branch as they are.");
}

/// How many `files` there are, and each of them, as one fact.
fn named_files(files: Vec<&String>, one: &str, more: &str) -> Vec<String> {
    let count = files.len();
    let name = |(at, file): (usize, &String)| match (at, count) {
        (0, 1) => format!("1 {one}: {file}"),
        (0, _) => format!("{count} {more}: {file}"),
        _ => format!(": {file}"),
    };
    files.into_iter().enumerate().map(name).collect()
}

/// Adds to `body` what most pull requests don't have.
fn say_what_is_unusual(pull: &PullRequest, body: &mut Body) {
    let to = &pull.to;
    if let Some(from) = &to.gets_from {
        body.say("This project gets its code from:");
        body.list([from.clone()]);
    }
    match pull.continued.as_ref().map(|earlier| earlier.standing) {
        Some(Standing::Merged) => body.say(MERGED),
        Some(Standing::Closed) => body.say(CLOSED),
        Some(Standing::Open) | None => {}
    }
    if let OpenedBy::AnyOf(plugins) = &pull.opened_by {
        body.say("You open it on GitHub's page. More than one plugin could:");
        body.list(plugins.iter().cloned());
    }
    if pull.brings_newest {
        let base = &to.base;
        body.say(format!(
            "Brings the newest code of {base} into that branch."
        ));
    }
    if let Some(Identity { name, email }) = &to.identity {
        body.say("Commits as, which this project says:");
        body.list([email.clone(), name.clone()]);
    }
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
            DialogChoice::approve("Add to the pull request").noted("sends the code to GitHub")
        }
        Answer::Send => {
            DialogChoice::approve("Open a pull request").noted("sends the code to GitHub")
        }
        Answer::Edit => DialogChoice::new("Edit title and description", Some('e'))
            .noted("then you come back here")
            .early(),
        Answer::OnlyFiles => {
            DialogChoice::new("Only change my files", Some('f')).noted("nothing goes to GitHub")
        }
        Answer::KeepReviewing => DialogChoice::new("Keep reviewing", Some('r'))
            .noted("nothing is sent or changed")
            .early(),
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
        Some(Answer::Edit) => Finish::Edit,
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

/// Spawns background destination probes for any canonical roots queued by
/// review RPCs or commands; [`destination_found`] receives each result.
pub(crate) fn spawn_probes(services: &mut RuntimeServices) {
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    let probes = externals.plugin_ui_mut().take_destination_probes();
    for probe in probes {
        let events = services.event_tx.clone();
        std::thread::spawn(move || {
            // It fails only when Ruvi is closing.
            let _ = events.send(AppEvent::DestinationFound(Box::new(probe.run())));
        });
    }
}

/// Applies a completed background destination probe: updates the cache, resumes
/// deferred review RPCs, and opens any waiting finish dialog (or finishes
/// locally) if the review is still current. Returns whether the screen changed.
pub(crate) fn destination_found(
    found: DestinationFound,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) -> bool {
    let Some(externals) = services.externals.as_mut() else {
        return false;
    };
    externals.plugin_ui_mut().destination_found(found, editor);
    let mut redraw = super::review::resume(editor, modal, services, Some(config));
    if let Some(externals) = services.externals.as_mut() {
        redraw |= super::plugin_ui::announce(externals.plugin_ui_mut(), editor, modal);
    }
    spawn_probes(services);
    redraw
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
