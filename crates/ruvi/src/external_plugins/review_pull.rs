//! Accepted code that goes to a pull request instead of the user's files
//! (decision 0078): what is sent, what the question about it needs, and the
//! end of a review that was sent.

use std::path::Path;

use ruvi_core::editor::EditorState;
use ruvi_core::pull_request::{
    Change, Continued, Destination, MAX_TITLE_CHARS, Sent, is_own_branch,
};
use ruvi_core::review::{DiffSide, HunkDecision, ReviewFile, ReviewSession};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    PULL_REQUEST_REFUSED, ReviewAppliedFile, ReviewBodyPart, ReviewContinues, ReviewId,
    ReviewPullRequest, ReviewPullRequestPlan, ReviewResolvedParams, ReviewSide,
};

use super::confirm::sanitize_line;
use super::host_ui::PluginUi;
use super::invalid;
use super::map_owners::names;
use super::map_review::leave_ended_map;
use super::review::{PluginReviews, ResolvedReview, decision_of, rejection_reasons};
use super::review_actions::{NO_REVIEW, REVIEW_CHANGED, ReviewAt, ReviewCommand};
use super::roots::Root;

/// Told when a review that is on its way is asked for something.
const IS_BEING_SENT: &str = "This review is being sent to GitHub";
/// Told when the title is empty.
const NEEDS_TITLE: &str = "A pull request needs a title: type it after the command";

/// The pull request that a review can become.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PullRequest {
    pub(crate) to: Destination,
    pub(crate) title: String,
    /// The accepted files, from the project's root.
    pub(crate) files: Vec<String>,
    /// Its description, in Markdown.
    pub(crate) body: String,
    /// The earlier one that gets this review.
    pub(crate) continued: Option<Continued>,
    /// Changes without an answer, which are left out.
    pub(crate) waiting: usize,
}

/// A review on its way to GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sending {
    pub(crate) review: u64,
    pub(crate) pull: PullRequest,
    pub(crate) changes: Vec<Change>,
}

/// How the sending of a review ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendEnd {
    pub(crate) review: u64,
    pub(crate) pull: PullRequest,
    pub(crate) result: Result<Sent, String>,
}

impl Sending {
    /// Sends it, which takes as long as the network does.
    pub(crate) fn run(self) -> SendEnd {
        let PullRequest {
            to,
            title,
            continued,
            ..
        } = &self.pull;
        let result = to.send(title, &self.changes, continued.as_ref());
        SendEnd {
            review: self.review,
            pull: self.pull,
            result,
        }
    }
}

fn accepted(session: &ReviewSession) -> impl Iterator<Item = &ReviewFile> {
    session.files.iter().filter(|file| file.hunk_counts().0 > 0)
}

/// The parts of a description that are about something the user accepted.
fn body_of(session: &ReviewSession, parts: &[ReviewBodyPart]) -> String {
    let stays = |part: &&ReviewBodyPart| {
        let Some(target) = &part.target else {
            return true;
        };
        let named = |file: &&ReviewFile| names(Path::new(&target.file), &file.path);
        accepted(session).find(named).is_some_and(|file| {
            let Some(first) = target.line else {
                return true;
            };
            let side = match target.side {
                ReviewSide::New => DiffSide::Proposed,
                ReviewSide::Old => DiffSide::Base,
            };
            let last = target.end_line.unwrap_or(first).max(first);
            let hunks = file.hunks_on(side, first, last);
            let mut hunks = hunks.into_iter().map(|hunk| file.hunks[hunk].decision);
            hunks.any(|decision| decision == HunkDecision::Accepted)
        })
    };
    let parts = parts.iter().filter(stays).map(|part| part.text.trim());
    parts.collect::<Vec<_>>().join("\n\n")
}

/// The pull request that `session` can become, called `title`, as its plugin
/// planned it. `None` when nothing was accepted, or some of it isn't in a
/// project on GitHub.
fn pull_of(
    session: &ReviewSession,
    title: Option<&String>,
    plan: &ReviewPullRequestPlan,
) -> Option<PullRequest> {
    accepted(session).next()?;
    let to = Destination::find(&session.root)?;
    // Text without a file of the project has no place in a commit.
    let sendable = |file: &ReviewFile| {
        (file.disk.is_some() || file.deletes() || file.given_base) && to.holds(&file.path)
    };
    if !accepted(session).all(sendable) {
        return None;
    }
    let name = |file: &ReviewFile| {
        let inside = file.path.strip_prefix(&session.root);
        inside.unwrap_or(&file.path).display().to_string()
    };
    let files: Vec<_> = accepted(session).map(name).collect();
    let title = title.or(plan.title.as_ref()).unwrap_or(&session.title);
    let title = one_line(title);
    Some(PullRequest {
        title: title.or_else(|| one_line(&format!("Update {}", files.first()?)))?,
        files,
        body: body_of(session, &plan.body),
        continued: plan.continues.as_ref().map(|earlier| Continued {
            branch: earlier.branch.clone(),
            commit: earlier.commit.clone(),
        }),
        waiting: session.files.iter().map(|file| file.hunk_counts().2).sum(),
        to,
    })
}

/// `text` as a title: one line, with nothing in it that can't be seen.
fn one_line(text: &str) -> Option<String> {
    let line: String = sanitize_line(text).chars().take(MAX_TITLE_CHARS).collect();
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// What `file` holds with its accepted changes, for a commit.
fn change_of(file: &ReviewFile) -> Change {
    Change {
        path: file.path.clone(),
        before: file.before_text(),
        after: (!file.deletes()).then(|| file.reconstruct_final_text()),
    }
}

/// What `review/resolved` says of `session`, whose accepted code is not in
/// the user's files.
fn resolved(session: &ReviewSession) -> ResolvedReview {
    let file = |file: &ReviewFile| {
        let (accepted, rejected, pending) = file.hunk_counts();
        ReviewAppliedFile {
            path: Some(file.path.display().to_string()),
            buffer: None,
            version: None,
            deleted: file.deletes() && accepted > 0,
            accepted_hunks: accepted,
            rejected_hunks: rejected + pending,
            rejection_reasons: rejection_reasons(file),
            text: (!file.deletes() && accepted > 0).then(|| file.reconstruct_final_text()),
        }
    };
    ResolvedReview {
        plugin: session.plugin.clone(),
        params: ReviewResolvedParams {
            review: ReviewId(session.id),
            decision: decision_of(session),
            applied: session.files.iter().map(file).collect(),
            pull_request: None,
        },
    }
}

impl PluginReviews {
    /// Whether review `id` is on its way.
    pub(super) fn is_being_sent(&self, id: u64) -> bool {
        self.sending.contains_key(&id)
    }

    /// Drops what is known of the reviews that ended.
    fn forget_ended(&mut self) {
        let open = |id: &u64| self.store.sessions().iter().any(|s| s.id == *id);
        self.titles.retain(|id, _| open(id));
        self.plans.retain(|id, _| open(id));
    }

    /// Keeps what its plugin said of the pull request of review `id`.
    pub(super) fn plan(&mut self, id: u64, plan: Option<&ReviewPullRequestPlan>) {
        self.forget_ended();
        if let Some(plan) = plan {
            self.plans.insert(id, plan.clone());
        }
    }

    /// Whether Ruvi made the branch of `earlier` for `plugin`, in the
    /// repository of `to`.
    fn made(&self, plugin: &str, to: &Destination, earlier: &ReviewContinues) -> bool {
        let ReviewContinues { branch, ticket, .. } = earlier;
        is_own_branch(branch) && self.tickets.check(ticket, plugin, &to.repository, branch)
    }

    /// Checks the pull request that `plugin` plans for a review in `roots`.
    ///
    /// # Errors
    /// `PULL_REQUEST_REFUSED` when it continues one that it can't.
    pub(super) fn check_plan(
        &self,
        plugin: &str,
        roots: &[Root],
        plan: Option<&ReviewPullRequestPlan>,
    ) -> Result<(), ResponseError> {
        let Some(earlier) = plan.and_then(|plan| plan.continues.as_ref()) else {
            return Ok(());
        };
        let refused = |why: &str| Err(ResponseError::new(PULL_REQUEST_REFUSED, why));
        if !self.pull_requests {
            return refused("the user turned pull requests off");
        }
        let project = roots.first().map(Root::real);
        match project.and_then(Destination::find) {
            None => refused("the project has no place on GitHub"),
            Some(to) if self.made(plugin, &to, earlier) => Ok(()),
            Some(_) => refused("Ruvi didn't make this branch for this plugin"),
        }
    }
}

/// Checks that only a review that continues a pull request has `files` that
/// start from one.
pub(super) fn check_bases(
    files: &[ReviewFile],
    plan: Option<&ReviewPullRequestPlan>,
) -> Result<(), ResponseError> {
    let continues = plan.is_some_and(|plan| plan.offer && plan.continues.is_some());
    if !continues && files.iter().any(|file| file.given_base) {
        return Err(invalid("`base` needs a `pullRequest` that `continues`"));
    }
    Ok(())
}

impl PluginUi {
    /// What to say to any command on review `id` while it is on its way.
    pub(super) fn refuse_while_sent(&self, id: u64) -> Option<ReviewCommand> {
        let sent = self.reviews.is_being_sent(id);
        sent.then(|| ReviewCommand::Done(Some(IS_BEING_SENT.to_owned())))
    }

    /// The pull request that review `id` can become (`review_pull_request`).
    pub(super) fn pull_request(&self, id: u64) -> Option<PullRequest> {
        if !self.reviews.pull_requests {
            return None;
        }
        let session = self
            .reviews
            .store()
            .sessions()
            .iter()
            .find(|s| s.id == id)?;
        let planned = self.reviews.plans.get(&id).cloned().unwrap_or_default();
        if !planned.offer {
            return None;
        }
        let pull = pull_of(session, self.reviews.titles.get(&id), &planned)?;
        // The project can have another `origin` by now.
        let made = |earlier| self.reviews.made(&session.plugin, &pull.to, earlier);
        planned.continues.as_ref().is_none_or(made).then_some(pull)
    }

    /// `:reviewtitle {title}`: what the pull request of `review` is called.
    /// Asks about the end of the review again, with it.
    pub(super) fn title_review(
        &mut self,
        review: u64,
        typed: &str,
        editor: &mut EditorState,
    ) -> ReviewCommand {
        let Some(title) = one_line(typed) else {
            return ReviewCommand::Done(Some(NEEDS_TITLE.to_owned()));
        };
        self.reviews.forget_ended();
        self.reviews.titles.insert(review, title);
        self.ask_or_finish(review, editor, false)
    }

    /// Takes review `review` as the user said yes to it, to send it as `pull`.
    /// It stays open until it arrived.
    ///
    /// # Errors
    /// What to say when it changed since the question.
    pub(crate) fn start_sending(
        &mut self,
        review: ReviewAt,
        pull: PullRequest,
    ) -> Result<Sending, String> {
        if !self.is_current(review) {
            return Err(REVIEW_CHANGED.to_owned());
        }
        let mut sessions = self.reviews.store().sessions().iter();
        let session = sessions
            .find(|s| s.id == review.id())
            .ok_or_else(|| NO_REVIEW.to_owned())?;
        let changes = accepted(session).map(change_of).collect();
        let resolved = resolved(session);
        let review = session.id;
        self.reviews.sending.insert(review, resolved);
        Ok(Sending {
            review,
            pull,
            changes,
        })
    }

    /// Ends the review of `end` when it arrived. It stays open when not.
    pub(crate) fn sending_ended(&mut self, end: &SendEnd, editor: &mut EditorState) {
        let Some(mut resolved) = self.reviews.sending.remove(&end.review) else {
            return;
        };
        let Ok(sent) = &end.result else {
            return;
        };
        let back = self.back_from_map(end.review, editor);
        // Its plugin may have ended meanwhile, and the review with it.
        if self.reviews.store.remove(end.review).is_none() {
            return;
        }
        self.reviews.close_view(editor, end.review);
        let repository = &end.pull.to.repository;
        let tickets = &self.reviews.tickets;
        let ticket = tickets.issue(&resolved.plugin, repository, &sent.branch);
        resolved.params.pull_request = Some(ReviewPullRequest {
            repository: end.pull.to.repository.clone(),
            base: end.pull.to.base.clone(),
            branch: sent.branch.clone(),
            commit: sent.commit.clone(),
            // Without one the next review starts a pull request of its own.
            ticket: ticket.unwrap_or_default(),
        });
        self.resolved.push(resolved);
        leave_ended_map(back, editor);
    }
}

#[cfg(test)]
#[path = "review_pull_tests.rs"]
pub(crate) mod tests;
