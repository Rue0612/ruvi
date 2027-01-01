//! Accepted code that goes to a pull request instead of the user's files
//! (decision 0122): what is sent, what the question about it needs, and the
//! end of a review that was sent.

use std::path::Path;

use ruvi_core::editor::EditorState;
use ruvi_core::pull_request::{
    Change, Continued, Destination, MAX_TITLE_CHARS, Sent, Standing, fitted, is_own_branch,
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
pub(super) use super::review_destination::{CacheLookup, EarlierLookup, PullLookup};
use super::review_direct::all_accepted;
use super::review_opener::OpenedBy;
use super::review_text::{Planned, PullText};
use super::roots::Root;

/// Told when a review that is on its way is asked for something.
const IS_BEING_SENT: &str = "This review is being sent to GitHub";

/// The pull request that a review can become.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PullRequest {
    pub(crate) to: Destination,
    pub(crate) title: String,
    /// The accepted files, from the project's root, as Git writes them.
    pub(crate) files: Vec<String>,
    /// Those of them that the change deletes.
    pub(crate) deleted: Vec<String>,
    /// Its description, in Markdown.
    pub(crate) body: String,
    /// The earlier one that gets this review.
    pub(crate) continued: Option<Continued>,
    /// Whether it says what files of that one become on the newest base
    /// branch, which is joined into its branch then.
    pub(crate) brings_newest: bool,
    /// Whether all of it goes before the user read it (decision 0155).
    pub(crate) unread: bool,
    pub(crate) opened_by: OpenedBy,
    /// Whether the user wrote some of its text before the review changed.
    pub(crate) text_is_older: bool,
}

impl PullRequest {
    /// The earlier one that it adds to, while that one is open.
    pub(crate) fn adds_to(&self) -> Option<&Continued> {
        let earlier = self.continued.as_ref();
        earlier.filter(|earlier| earlier.standing == Standing::Open)
    }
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

pub(super) fn accepted(session: &ReviewSession) -> impl Iterator<Item = &ReviewFile> {
    session.files.iter().filter(|file| file.hunk_counts().0 > 0)
}

/// What `plan` and the accepted code of `session` make of a pull request.
pub(super) fn planned(session: &ReviewSession, plan: &ReviewPullRequestPlan) -> Planned {
    Planned {
        title: one_line(plan.title.as_ref().unwrap_or(&session.title)),
        body: body_of(session, &plan.body),
        changes: accepted(session).map(change_of).collect(),
    }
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

/// The pull request that `session` can become, with the `text` of the user, as
/// its plugin planned it. `None` when nothing was accepted, or some of it isn't in a
/// project on GitHub.
fn pull_of(
    session: &ReviewSession,
    text: Option<&PullText>,
    plan: &ReviewPullRequestPlan,
    to: Destination,
) -> Option<PullRequest> {
    accepted(session).next()?;
    // Text without a file of the project has no place in a commit.
    let sendable = |file: &ReviewFile| {
        (file.disk.is_some() || file.deletes() || file.given_base) && to.holds(&file.path)
    };
    if !accepted(session).all(sendable) {
        return None;
    }
    let name = |file: &ReviewFile| to.inside(&file.path).ok();
    let files: Vec<_> = accepted(session).filter_map(name).collect();
    let goes = accepted(session).filter(|file| file.deletes());
    let deleted = goes.filter_map(name).collect();
    let planned = planned(session, plan);
    let text_is_older = text.is_some_and(|text| text.is_older_than(&planned));
    let title = text.and_then(|text| text.title.as_ref());
    let title = title.map_or(planned.title, |title| Some(title.text.clone()));
    let body = text.and_then(|text| text.body.as_ref());
    let body = body.map_or(planned.body, |body| body.text.clone());
    Some(PullRequest {
        title: title.or_else(|| one_line(&format!("Update {}", files.first()?)))?,
        files,
        deleted,
        body: fitted(body),
        text_is_older,
        continued: None,
        brings_newest: false,
        unread: false,
        opened_by: OpenedBy::User,
        to,
    })
}

/// `text` as a title: one line, with nothing in it that can't be seen.
pub(super) fn one_line(text: &str) -> Option<String> {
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
        on_pull: file.given_base,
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
    pub(super) fn forget_ended(&mut self) {
        let open = |id: &u64| self.store.sessions().iter().any(|s| s.id == *id);
        self.texts.retain(|id, _| open(id));
        self.plans.retain(|id, _| open(id));
        self.direct.asked.retain(open);
        self.openers.keep_only(open);
        self.destinations.keep_only_open(open);
    }

    /// Keeps what its plugin said of the pull request of review `id`, and
    /// pre-resolves its destination in the background when pull requests are
    /// enabled.
    pub(super) fn plan(&mut self, id: u64, plan: Option<&ReviewPullRequestPlan>) {
        self.forget_ended();
        self.openers.forget(id);
        if let Some(plan) = plan {
            self.plans.insert(id, plan.clone());
        }
        if self.pull_requests
            && plan.is_none_or(|p| p.offer)
            && let Some(session) = self.store.sessions().iter().find(|s| s.id == id)
            && !session.read_only
            && session.list.is_none()
        {
            let root = session.root.clone();
            self.destinations.prefetch(&root);
        }
    }

    /// What Ruvi sent to the pull request `earlier` for `plugin`. `None` when
    /// it didn't, or not last.
    fn sent(&self, plugin: &str, earlier: &ReviewContinues) -> Option<Continued> {
        let sent = self.tickets.open(plugin, &earlier.ticket)?;
        let same = sent.branch == earlier.branch && sent.commit == earlier.commit;
        (same && is_own_branch(&sent.branch)).then_some(sent)
    }

    /// Non-blocking lookup of the pull request that `plugin` continues with a
    /// review in `roots`. Returns [`EarlierLookup::Pending`] on a destination
    /// cache miss and enqueues a deduplicated background probe.
    pub(super) fn earlier_lookup(
        &mut self,
        plugin: &str,
        roots: &[Root],
        plan: Option<&ReviewPullRequestPlan>,
    ) -> EarlierLookup {
        let planned = plan.filter(|plan| plan.offer);
        let Some(earlier) = planned.and_then(|plan| plan.continues.as_ref()) else {
            return EarlierLookup::Ready(Ok(None));
        };
        let refused =
            |why: &str| EarlierLookup::Ready(Err(ResponseError::new(PULL_REQUEST_REFUSED, why)));
        if !self.pull_requests {
            return refused("the user turned pull requests off");
        }
        // Before Git runs: a plugin can ask this as often as it likes.
        let Some(sent) = self.sent(plugin, earlier) else {
            return refused("Ruvi didn't send this commit for this plugin");
        };
        let Some(project) = roots.first().map(Root::real) else {
            return refused("the project is not where the pull request is");
        };
        match self.destinations.get(project) {
            CacheLookup::Hit(to) if self.serves(&to) && to.repository == sent.repository => {
                EarlierLookup::Ready(Ok(Some(Box::new(Earlier { to: *to, sent }))))
            }
            CacheLookup::Hit(_) | CacheLookup::Absent => {
                refused("the project is not where the pull request is")
            }
            CacheLookup::Miss => EarlierLookup::Pending(self.destinations.request_probe(project)),
        }
    }

    /// The pull request that `plugin` continues with a review in `roots`, using
    /// the cached destination.
    ///
    /// # Errors
    /// `PULL_REQUEST_REFUSED` when it continues one that it can't.
    pub(super) fn earlier(
        &mut self,
        plugin: &str,
        roots: &[Root],
        plan: Option<&ReviewPullRequestPlan>,
    ) -> Result<Option<Earlier>, ResponseError> {
        match self.earlier_lookup(plugin, roots, plan) {
            EarlierLookup::Ready(result) => result.map(|earlier| earlier.map(|e| *e)),
            EarlierLookup::Pending(_) => Err(ResponseError::new(
                PULL_REQUEST_REFUSED,
                "the project is not where the pull request is",
            )),
        }
    }

    /// Whether reviews of the project of `to` may become pull requests: not
    /// where plugins can read what Ruvi makes its tickets with.
    fn serves(&self, to: &Destination) -> bool {
        self.pull_requests && !self.tickets.key_is_in(to.root())
    }
}

/// The pull request that a review continues.
#[derive(Debug)]
pub(super) struct Earlier {
    to: Destination,
    sent: Continued,
}

/// Whether each text that `files` were given is one the user accepted, by
/// the ticket of `sent`.
fn starts_from(files: &[ReviewFile], to: &Destination, sent: &Continued) -> bool {
    let mut given = files.iter().filter(|file| file.given_base);
    given.all(|file| {
        let path = to.inside(&file.path);
        path.is_ok_and(|path| sent.accepted(&path, &file.before_text()))
    })
}

/// Checks that only a review that continues a pull request has `files` that
/// start from one, and from what the user accepted there.
///
/// # Errors
/// `PULL_REQUEST_REFUSED` when it is another text.
pub(super) fn check_bases(
    files: &[ReviewFile],
    earlier: Option<&Earlier>,
) -> Result<(), ResponseError> {
    match earlier {
        None if files.iter().any(|file| file.given_base) => {
            Err(invalid("`base` needs a `pullRequest` that `continues`"))
        }
        Some(Earlier { to, sent }) if !starts_from(files, to, sent) => Err(ResponseError::new(
            PULL_REQUEST_REFUSED,
            "a `base` is not the text that was accepted",
        )),
        _ => Ok(()),
    }
}

impl PluginUi {
    /// What to say to any command on review `id` while it is on its way.
    pub(super) fn refuse_while_sent(&self, id: u64) -> Option<ReviewCommand> {
        let sent = self.reviews.is_being_sent(id);
        sent.then(|| ReviewCommand::Done(Some(IS_BEING_SENT.to_owned())))
    }

    /// Builds the pull request for `session` given a resolved `Destination`.
    pub(super) fn pull_request_with(
        &self,
        session: &ReviewSession,
        to: Destination,
    ) -> Option<PullRequest> {
        if !self.reviews.pull_requests || session.read_only || session.list.is_some() {
            return None;
        }
        let id = session.id;
        let planned = self.reviews.plans.get(&id).cloned().unwrap_or_default();
        if !planned.offer {
            return None;
        }
        let mut pull = pull_of(session, self.reviews.texts.get(&id), &planned, to)?;
        if !self.reviews.serves(&pull.to) {
            return None;
        }
        if let Some(earlier) = &planned.continues {
            let mut sent = self.reviews.sent(&session.plugin, earlier)?;
            // The project can have another `origin` by now.
            let same = sent.repository == pull.to.repository;
            if !same || !starts_from(&session.files, &pull.to, &sent) {
                return None;
            }
            sent.standing = self.reviews.openers.standing(id);
            let solves = |file: &ReviewFile| {
                let path = pull.to.inside(&file.path);
                path.is_ok_and(|path| sent.is_solved_by(&path, file.given_base))
            };
            // After a merge the new one starts from the newest code anyway.
            let is_merged = sent.standing == Standing::Merged;
            pull.brings_newest = !is_merged && accepted(session).any(solves);
            pull.continued = Some(sent);
        }
        pull.opened_by = self.reviews.openers.opened_by();
        Some(pull)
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
        // The review keeps its answers: if this fails, nothing was read.
        let all = pull.unread.then(|| all_accepted(session));
        let session = all.as_ref().unwrap_or(session);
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
            // Its plugin may ask again.
            self.reviews.direct.asked.remove(&end.review);
            return;
        };
        self.reviews.openers.open(&resolved.plugin, end, sent);
        let back = self.back_from_map(end.review, editor);
        // Its plugin may have ended meanwhile, and the review with it.
        if self.reviews.store.remove(end.review).is_none() {
            return;
        }
        self.reviews.close_view(editor, end.review);
        let to = &end.pull.to;
        let (repository, branch) = (to.repository.clone(), sent.branch.clone());
        let mut all = match end.pull.continued.clone() {
            // What was accepted before still is.
            Some(earlier) => earlier.moved(branch, sent.commit.clone()),
            None => Continued::new(repository, branch, sent.commit.clone()),
        };
        for file in &resolved.params.applied {
            let path = file.path.as_deref().map(Path::new);
            if (file.deleted || file.text.is_some())
                && let Some(Ok(path)) = path.map(|path| to.inside(path))
            {
                all.accept(path, file.text.as_deref());
            }
        }
        let ticket = self.reviews.tickets.issue(&resolved.plugin, &all);
        resolved.params.pull_request = Some(ReviewPullRequest {
            repository: all.repository,
            base: to.base.clone(),
            branch: all.branch,
            commit: all.commit,
            // Without one the next review starts a pull request of its own.
            ticket: ticket.unwrap_or_default(),
            unread: end.pull.unread,
        });
        self.resolved.push(resolved);
        leave_ended_map(back, editor);
    }
}

#[cfg(test)]
#[path = "review_pull_tests.rs"]
pub(crate) mod tests;
