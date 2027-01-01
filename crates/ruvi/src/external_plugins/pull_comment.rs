//! The user's notes on a pull request, sent as one comment by the plugin with
//! `pull-requests` (decision 0162). It happens only after the user's yes to
//! the whole text, and approves nothing.

use std::collections::BTreeMap;

use ruvi_protocols::plugin::PullRequestCommentParams;
use ruvi_protocols::plugin_host::Commented;

use super::Externals;
use super::confirm::sanitize_line;
use super::pull_end::ReadingEnd;
use super::review::PluginReviews;
use super::review_opener::OpenedBy;

/// Longest comment that GitHub takes.
const MAX_COMMENT_CHARS: usize = 65_536;
/// Why a comment without an id is none.
const NO_ID: &str = "the plugin gave no comment";

/// Whether the notes of a reading can go to GitHub from here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommentWay {
    /// No plugin sends them, or several could.
    Nobody,
    Plugin(String),
    /// These same notes went there already.
    Sent,
    /// GitHub takes no comment that long.
    TooLong,
}

/// The comments of the user that a plugin sends.
#[derive(Clone, Debug, Default)]
pub(super) struct Comments {
    /// For the host: which plugin, and what.
    wanted: Vec<(String, PullRequestCommentParams)>,
    /// The last one of each pull request, by repository and number: on its way,
    /// or there.
    sent: BTreeMap<(String, u32), String>,
}

impl PluginReviews {
    /// How `body`, about pull request `number` of `repository`, can go there.
    pub(super) fn comment_way(&self, repository: &str, number: u32, body: &str) -> CommentWay {
        let key = (repository.to_owned(), number);
        if self
            .readings
            .comments
            .sent
            .get(&key)
            .is_some_and(|sent| sent == body)
        {
            return CommentWay::Sent;
        }
        match self.openers.opened_by() {
            OpenedBy::Plugin(_) if body.chars().nth(MAX_COMMENT_CHARS).is_some() => {
                CommentWay::TooLong
            }
            OpenedBy::Plugin(plugin) => CommentWay::Plugin(plugin),
            OpenedBy::User | OpenedBy::AnyOf(_) => CommentWay::Nobody,
        }
    }

    /// Has the plugin of `end` send its notes, after the user's yes. Returns
    /// what to say meanwhile.
    pub(crate) fn send_notes(&mut self, end: &ReadingEnd) -> Option<String> {
        let CommentWay::Plugin(plugin) = &end.comment_way else {
            return None;
        };
        let params = PullRequestCommentParams {
            repository: end.repository.clone(),
            number: end.number,
            body: end.comment(),
        };
        let comments = &mut self.readings.comments;
        let key = (params.repository.clone(), params.number);
        comments.sent.insert(key, params.body.clone());
        comments.wanted.push((plugin.clone(), params));
        Some(format!("Sending your notes to #{}…", end.number))
    }

    /// Takes what came of a comment. Returns what to say of it.
    pub(super) fn commented(&mut self, comment: Commented) -> String {
        let Commented { params, result } = comment;
        let (repository, number) = (params.repository, params.number);
        let result = result.and_then(|id| match id {
            0 => Err(NO_ID.to_owned()),
            id => Ok(id),
        });
        match result {
            // Ruvi makes it, so a plugin can't send the user to another page.
            Ok(id) => format!(
                "Your notes are on #{number}: https://github.com/{repository}/pull/{number}#issuecomment-{id}"
            ),
            Err(why) => {
                let sent = &mut self.readings.comments.sent;
                let key = (repository, number);
                if sent.get(&key) == Some(&params.body) {
                    sent.remove(&key);
                }
                format!(
                    "Your notes may not be on #{number}: {}. Look at its page before you send them again",
                    sanitize_line(&why)
                )
            }
        }
    }
}

impl Externals {
    /// Has the plugins send the comments that the user said yes to.
    pub(super) fn send_comments(&mut self) {
        for (plugin, params) in self.ui.reviews.readings.comments.wanted.drain(..) {
            self.host.comment_on_pull(&plugin, params);
        }
    }
}

#[cfg(test)]
#[path = "pull_comment_tests.rs"]
mod tests;
