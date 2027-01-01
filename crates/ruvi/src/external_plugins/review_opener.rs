//! The plugin that opens the pull request of an accepted review, in place of
//! GitHub's page (decision 0161). Ruvi asks it how an earlier pull request
//! stands before the user is asked, and for the new one after their yes and
//! the push. It never gets code, and nobody else can ask it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::time::SystemTime;

use ruvi_core::editor::EditorState;
use ruvi_core::pull_request::{Sent, Standing};
use ruvi_protocols::plugin::{
    PullRequestOpenParams, PullRequestState, PullRequestStateParams, ReviewId,
    ReviewPullRequestParams, methods,
};

use ruvi_protocols::plugin_host::HostEvent;

use super::confirm::sanitize_line;
use super::host_ui::{Notice, PluginUi};
use super::review_actions::ReviewCommand;
use super::review_pull::{PullRequest, SendEnd};
use super::{Externals, browser, to_value};

/// Said while the plugin looks at GitHub.
const ASKING: &str = "Asking GitHub how the earlier pull request stands…";
/// Why a pull request without a number is none.
const NO_NUMBER: &str = "the plugin gave no number";

/// Who opens the pull request once its branch is on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OpenedBy {
    /// The user, on GitHub's page.
    User,
    Plugin(String),
    /// The user too, because each of these plugins could.
    AnyOf(Vec<String>),
}

/// What waits for the plugin to say how an earlier pull request stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Then {
    /// The end of the review, after its last answer or not.
    Finish { after_last: bool },
    /// The question about a review that nobody read (decision 0155).
    AskUnread,
}

/// How the pull request that a review continues stands.
#[derive(Clone, Debug)]
enum Earlier {
    /// The plugin is asked about the one of this branch.
    Asked(String, Then),
    Known(Standing),
}

/// What the host has to ask a plugin about review `review`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Wanted {
    Open(PullRequestOpenParams),
    State(PullRequestStateParams),
}

/// A finished review whose pull request a plugin opens now.
#[derive(Clone, Debug)]
struct Opening {
    /// The plugin that made the review.
    plugin: String,
    repository: String,
    branch: String,
    /// What was said of the push.
    sent: String,
    /// GitHub's page, filled in, for when it can't.
    page: String,
}

/// The plugins that open pull requests, and what they are at.
#[derive(Clone, Debug, Default)]
pub(super) struct Openers {
    /// Those with `pull-requests`.
    pub(super) plugins: BTreeSet<String>,
    /// By the id of the open review.
    earlier: BTreeMap<u64, Earlier>,
    /// By the id of the finished review.
    opening: BTreeMap<u64, Opening>,
    /// Questions for the host: which plugin, about which review, and what.
    wanted: Vec<(String, u64, Wanted)>,
    /// The review whose end goes on, and whether after its last answer.
    resumed: Option<(u64, bool)>,
}

impl Openers {
    /// Who opens the next pull request.
    pub(super) fn opened_by(&self) -> OpenedBy {
        let mut plugins = self.plugins.iter().cloned();
        match (plugins.next(), plugins.len()) {
            (None, _) => OpenedBy::User,
            (Some(only), 0) => OpenedBy::Plugin(only),
            _ => OpenedBy::AnyOf(self.plugins.iter().cloned().collect()),
        }
    }

    /// What the plugin said of the pull request that `review` continues.
    pub(super) fn standing(&self, review: u64) -> Standing {
        match self.earlier.get(&review) {
            Some(Earlier::Known(standing)) => *standing,
            _ => Standing::Open,
        }
    }

    /// Whether the plugin is being asked about the one of `review`.
    pub(super) fn is_asked(&self, review: u64) -> bool {
        matches!(self.earlier.get(&review), Some(Earlier::Asked(..)))
    }

    /// Forgets what was known of `review`: it can be another by now.
    pub(super) fn forget(&mut self, review: u64) {
        self.earlier.remove(&review);
    }

    /// The same for an answer that came, but not for one on its way.
    pub(super) fn forget_known(&mut self, review: u64) {
        if !self.is_asked(review) {
            self.forget(review);
        }
    }

    pub(super) fn keep_only(&mut self, is_open: impl Fn(&u64) -> bool) {
        self.earlier.retain(|review, _| is_open(review));
    }

    /// Asks how the pull request stands that `pull`, of `review`, goes on.
    /// Returns whether `then` has to wait for the answer.
    pub(super) fn waits(&mut self, review: u64, pull: &PullRequest, then: Then) -> bool {
        let (Some(earlier), OpenedBy::Plugin(plugin)) = (&pull.continued, &pull.opened_by) else {
            return false;
        };
        match self.earlier.get(&review) {
            Some(Earlier::Known(_)) => return false,
            Some(Earlier::Asked(branch, _)) if *branch == earlier.branch => {}
            _ => {
                let params = PullRequestStateParams {
                    repository: earlier.repository.clone(),
                    branch: earlier.branch.clone(),
                };
                let wanted = (plugin.clone(), review, Wanted::State(params));
                self.wanted.push(wanted);
            }
        }
        let asked = Earlier::Asked(earlier.branch.clone(), then);
        self.earlier.insert(review, asked);
        true
    }

    /// Takes what the plugin said of the pull request that `review` goes on.
    /// Without an answer it counts as open, as without the plugin.
    pub(super) fn said(&mut self, review: u64, about: &str, state: Option<PullRequestState>) {
        let then = match self.earlier.get(&review) {
            Some(Earlier::Asked(branch, then)) if branch == about => *then,
            _ => return,
        };
        let standing = match state {
            Some(PullRequestState::Closed) => Standing::Closed,
            Some(PullRequestState::Merged) => Standing::Merged,
            Some(PullRequestState::Open | PullRequestState::None) | None => Standing::Open,
        };
        self.earlier.insert(review, Earlier::Known(standing));
        if let Then::Finish { after_last } = then {
            self.resumed = Some((review, after_last));
        }
    }

    /// Has the plugin of `end` open the pull request of `sent`, made from a
    /// review of `plugin`.
    pub(super) fn open(&mut self, plugin: &str, end: &SendEnd, sent: &Sent) {
        let pull = &end.pull;
        let OpenedBy::Plugin(opener) = &pull.opened_by else {
            return;
        };
        let params = PullRequestOpenParams {
            repository: pull.to.repository.clone(),
            base: pull.to.base.clone(),
            branch: sent.branch.clone(),
            commit: sent.commit.clone(),
            title: pull.title.clone(),
            body: pull.body.clone(),
        };
        let opening = Opening {
            plugin: plugin.to_owned(),
            repository: params.repository.clone(),
            branch: params.branch.clone(),
            sent: end.said(sent),
            page: pull.to.page(&sent.branch, &pull.title, &pull.body),
        };
        self.opening.insert(end.review, opening);
        let wanted = (opener.clone(), end.review, Wanted::Open(params));
        self.wanted.push(wanted);
    }
}

impl SendEnd {
    /// Whether it went to the pull request that the review continues.
    pub(crate) fn is_added(&self, sent: &Sent) -> bool {
        let earlier = self.pull.continued.as_ref();
        earlier.is_some_and(|earlier| earlier.branch == sent.branch)
    }

    /// What to say of the push.
    pub(crate) fn said(&self, sent: &Sent) -> String {
        let done = if self.is_added(sent) {
            "Added to"
        } else {
            "Sent to"
        };
        let mut said = format!("{done} {}.", sent.branch);
        // The review didn't show that code.
        if !sent.joined.is_empty() {
            let files: Vec<_> = sent.joined.iter().map(|file| sanitize_line(file)).collect();
            let files = files.join(", ");
            let _ = write!(
                said,
                " It also has changes that no review showed you: {files}. Read them on GitHub."
            );
        }
        said
    }
}

impl PluginUi {
    /// What to say while `pull`, of `review`, waits to hear how the earlier
    /// pull request stands.
    pub(super) fn wait_for_standing(
        &mut self,
        review: u64,
        pull: &PullRequest,
        after_last: bool,
    ) -> Option<ReviewCommand> {
        let then = Then::Finish { after_last };
        let waits = self.reviews.openers.waits(review, pull, then);
        waits.then(|| ReviewCommand::Done(Some(ASKING.to_owned())))
    }

    /// Goes on with the end of a review that waited for a plugin or a
    /// background destination probe. `None` when there is none, the review
    /// changed meanwhile, or the user left that review.
    pub(crate) fn resume_finish(&mut self, editor: &mut EditorState) -> Option<ReviewCommand> {
        if let Some((review, after_last)) = self.reviews.openers.resumed.take() {
            if !self.is_viewing(review, editor) || self.reviews.is_being_sent(review) {
                return None;
            }
            let mut command = self.ask_again(review, editor, after_last);
            if let ReviewCommand::ConfirmFinish { by_itself, .. } = &mut command {
                *by_itself = true;
            }
            return Some(command);
        }
        let pending = self.reviews.destinations.take_resumed_finish()?;
        let _ = self.sync_reviews(editor);
        if !self.is_current(pending.review)
            || !self.is_viewing(pending.review.id(), editor)
            || self.reviews.is_being_sent(pending.review.id())
        {
            return None;
        }
        let mut command = self.ask_again(pending.review.id(), editor, pending.after_last);
        if let ReviewCommand::ConfirmFinish { by_itself, .. } = &mut command {
            *by_itself = true;
        }
        Some(command)
    }

    /// Takes what came of the pull request of the finished `review`: tells its
    /// plugin, or opens GitHub's page. Returns what to say.
    pub(super) fn pull_opened(
        &mut self,
        review: u64,
        result: Result<u32, String>,
    ) -> Option<String> {
        let opening = self.reviews.openers.opening.remove(&review)?;
        let result = result.and_then(|number| match number {
            0 => Err(NO_NUMBER.to_owned()),
            number => Ok(number),
        });
        let sent = &opening.sent;
        let number = match result {
            Ok(number) => number,
            Err(why) => {
                let why = sanitize_line(&why);
                let page = &opening.page;
                let next = match browser::start(page, &self.browser) {
                    Ok(()) => "Create it in your browser".to_owned(),
                    Err(err) => format!("And {err}: {page}"),
                };
                return Some(format!("{sent} The pull request isn't open: {why}. {next}"));
            }
        };
        // Ruvi makes it, so a plugin can't send the user to another page.
        let url = format!("https://github.com/{}/pull/{number}", opening.repository);
        let said = format!("{sent} Pull request #{number}: {url}");
        let params = ReviewPullRequestParams {
            review: ReviewId(review),
            repository: opening.repository,
            branch: opening.branch,
            number,
            url,
        };
        self.opened.push(Notice {
            plugin: opening.plugin,
            method: methods::REVIEW_PULL_REQUEST,
            params: to_value(&params),
        });
        Some(said)
    }
}

impl Externals {
    /// Takes an answer about pull requests. Returns what to say of it.
    pub(super) fn take_pull_answer(&mut self, event: HostEvent) -> Option<String> {
        match event {
            HostEvent::PullsListed {
                plugin,
                params,
                result,
            } => {
                let pulls = &mut self.ui.pulls;
                pulls.listed(&plugin, &params.repository, result, SystemTime::now());
                None
            }
            HostEvent::PullState {
                review,
                params,
                state,
            } => {
                let openers = &mut self.ui.reviews.openers;
                openers.said(review, &params.branch, state);
                None
            }
            HostEvent::PullOpened { review, result, .. } => self.ui.pull_opened(review, result),
            HostEvent::PullCommented(comment) => Some(self.ui.reviews.commented(comment)),
            _ => None,
        }
    }

    /// Asks the plugins what the reviews want to know of them.
    pub(super) fn ask_openers(&mut self) {
        for (plugin, review, wanted) in self.ui.reviews.openers.wanted.drain(..) {
            match wanted {
                Wanted::Open(params) => self.host.open_pull(&plugin, review, params),
                Wanted::State(params) => self.host.ask_pull_state(&plugin, review, params),
            }
        }
    }
}

#[cfg(test)]
impl Openers {
    /// The questions for the host, as `plugin method`.
    pub(super) fn take_wanted(&mut self) -> Vec<String> {
        let name = |wanted: &Wanted| match wanted {
            Wanted::Open(params) => format!("open {} {}", params.branch, params.title),
            Wanted::State(params) => format!("state {}", params.branch),
        };
        let wanted = self.wanted.drain(..);
        wanted
            .map(|(plugin, _, wanted)| format!("{plugin} {}", name(&wanted)))
            .collect()
    }
}
