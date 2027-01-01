//! "Just make the pull request" (decision 0155): a review whose plugin asks to
//! send all of it to GitHub before the user read it. Ruvi decides by itself
//! whether the user may be asked, and a review that can't go that way stays as
//! any other.

use std::collections::BTreeSet;

use ruvi_core::editor::EditorState;
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};

use crate::config::PullRequestsConfig;

use super::confirm::sanitize_line;
use super::host_ui::{PluginUi, not_applied};
use super::review::PluginReviews;
use super::review_actions::{ReviewAt, Tally, at};
use super::review_opener::Then;
use super::review_pull::{PullLookup, PullRequest};
use super::review_runs::{ATTRIBUTES_NAME, MANIFEST_NAME, unread_files};

/// Before the reason why a review has to be read.
const READ_IT: &str = "Read this review before it goes to GitHub";
const NO_PULL_REQUEST: &str = "it can't become a pull request";
const BRINGS_NEWEST: &str = "it solves a conflict";
const USER_CHANGED: &str = "you changed it after its plugin checked it";
const UNSURE: &str = "Ruvi couldn't read every Cargo.toml of the project";
/// What an earlier review can have sent that nobody here can look at again,
/// by file name.
const EARLIER: &[(&str, &str)] = &[
    (MANIFEST_NAME, "its pull request changed what a build runs"),
    (
        ATTRIBUTES_NAME,
        "its pull request changed what GitHub shows",
    ),
];

/// What reviews may go to GitHub before they are read.
#[derive(Clone, Debug, Default)]
pub(super) struct DirectWay {
    /// `direct_pull_requests` in `config.toml`.
    pub(super) listed: Vec<String>,
    /// The reviews whose question was settled: each has one.
    pub(super) asked: BTreeSet<u64>,
}

impl PluginReviews {
    /// Takes the options about pull requests from `config.toml`.
    pub(super) fn set_pull_requests(&mut self, config: &PullRequestsConfig) {
        self.pull_requests = config.review_pull_request;
        self.direct.listed.clone_from(&config.direct_pull_requests);
    }
}

/// Outcome when checking whether an unread review may go directly to GitHub.
enum UnreadError {
    /// Destination probe is still running; retry once it completes.
    Pending,
    /// Why it has to be read, for the user.
    Read(String),
}
/// What comes of a plugin that asks for the direct way.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Direct {
    /// Ask the user whether to send it.
    Ask(ReviewAt, Box<PullRequest>),
    /// Say why it has to be read.
    Read(String),
}

/// `session` as if the user had accepted all of it.
pub(super) fn all_accepted(session: &ReviewSession) -> ReviewSession {
    let mut all = session.clone();
    let hunks = all.files.iter_mut().flat_map(|file| &mut file.hunks);
    hunks.for_each(|hunk| hunk.decision = HunkDecision::Accepted);
    all
}

impl PluginUi {
    /// The review whose plugin wants to skip the reading of it.
    fn wants_direct(&self) -> Option<u64> {
        let reviews = &self.reviews;
        let settled = |id: &u64| {
            reviews.direct.asked.contains(id)
                || reviews.is_being_sent(*id)
                || reviews.openers.is_asked(*id)
        };
        let mut plans = reviews.plans.iter();
        plans
            .find(|(id, plan)| plan.direct && !settled(id))
            .map(|(id, _)| *id)
    }

    /// Settles what comes of the next review that a plugin wants to send
    /// unread. Each review is settled once, so nobody is asked again and again.
    pub(crate) fn next_direct(&mut self, editor: &mut EditorState) -> Option<Direct> {
        let id = self.wants_direct()?;
        self.reviews.direct.asked.insert(id);
        if let Some(plan) = self.reviews.plans.get_mut(&id) {
            plan.direct = false;
        }
        // The user's last edits count too.
        let _ = self.sync_reviews(editor);
        let mut sessions = self.reviews.store().sessions().iter();
        let session = sessions.find(|s| s.id == id)?;
        let Tally {
            accepted, rejected, ..
        } = Tally::of(session);
        if accepted + rejected > 0 {
            // They read it already, and answer there.
            return None;
        }
        let review = at(session);
        Some(match self.unread_pull(id, editor) {
            Ok(pull) if self.reviews.openers.waits(id, &pull, Then::AskUnread) => {
                // It is not settled: this goes on with the answer.
                self.reviews.direct.asked.remove(&id);
                self.reviews.plans.get_mut(&id)?.direct = true;
                return None;
            }
            Err(UnreadError::Pending) => {
                // Destination probe is in flight: retry once it finishes.
                self.reviews.direct.asked.remove(&id);
                self.reviews.plans.get_mut(&id)?.direct = true;
                return None;
            }
            Ok(pull) => Direct::Ask(review, Box::new(pull)),
            Err(UnreadError::Read(why)) => Direct::Read(format!("{READ_IT}: {why}")),
        })
    }

    /// The pull request with all of review `id`, which nobody read.
    ///
    /// # Errors
    /// Why it has to be read, for the user, or [`UnreadError::Pending`] while
    /// the background destination probe runs.
    fn unread_pull(&mut self, id: u64, editor: &EditorState) -> Result<PullRequest, UnreadError> {
        let no_pull = || UnreadError::Read(NO_PULL_REQUEST.to_owned());
        let mut sessions = self.reviews.store().sessions().iter();
        let session = sessions.find(|s| s.id == id).ok_or_else(no_pull)?;
        if !self.reviews.direct.listed.contains(&session.plugin) {
            let plugin = &session.plugin;
            return Err(UnreadError::Read(format!(
                "`direct_pull_requests` doesn't name {plugin}"
            )));
        }
        if !session.files.iter().all(ReviewFile::is_as_proposed) {
            return Err(UnreadError::Read(USER_CHANGED.to_owned()));
        }
        let all = all_accepted(session);
        let mut pull = match self.pull_request_of_lookup(&all) {
            PullLookup::Ready(Some(pull)) => *pull,
            PullLookup::Ready(None) => return Err(no_pull()),
            PullLookup::Pending(_) => return Err(UnreadError::Pending),
        };
        if pull.brings_newest {
            return Err(UnreadError::Read(BRINGS_NEWEST.to_owned()));
        }
        // The folder lacks those files, so nobody here knows what they say.
        if let Some(earlier) = &pull.continued {
            let mut sent = EARLIER.iter();
            if let Some((_, why)) = sent.find(|(name, _)| earlier.changes_any(name)) {
                return Err(UnreadError::Read((*why).to_owned()));
            }
        }
        let unread = unread_files(&all, pull.to.root());
        if let Some(first) = unread.files.first() {
            let more = match unread.files.len() - 1 {
                0 => String::new(),
                more => format!(", and {more} more"),
            };
            let path = sanitize_line(&first.path);
            return Err(UnreadError::Read(format!("{path} {}{more}", first.when)));
        }
        if !unread.is_sure {
            return Err(UnreadError::Read(UNSURE.to_owned()));
        }
        if pull.continued.is_none()
            && let Some(why) = self.reviews.blocked(id, editor)
        {
            return Err(UnreadError::Read(not_applied(&why)));
        }
        pull.unread = true;
        Ok(pull)
    }

    /// Shows review `id`, or its map, as when the user opens it.
    pub(crate) fn show_review(&mut self, review: ReviewAt, editor: &mut EditorState) {
        let id = review.id();
        let from = editor.active_tab_id();
        let tab = self.maps.opened_by(id).or_else(|| self.reviews.tab_of(id));
        let Some(tab) = tab.filter(|tab| *tab != from) else {
            return;
        };
        if !self.is_viewing(id, editor) {
            self.reviews.return_to(id, from);
        }
        let _ = editor.switch_tab(tab);
    }
}
