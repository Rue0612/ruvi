//! What the review keys do (decision 0031). They are commands bound in
//! `[keymaps]` like any other (`<leader>hah` accept hunk, ...), and act on
//! the review in the active tab.

use ruvi_core::editor::EditorState;
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_modal::keymap_spec::DefaultBinding;

use super::host_ui::{PluginUi, not_applied};
use super::manifest_cache::{CHECKING_MANIFESTS, PendingFinish};
use super::map_review::leave_ended_map;
use super::pull_read::ReadingEnd;
use super::review::{going_files, unsaved_files};
use super::review_list::LeftOut;
use super::review_pull::PullRequest;
use super::review_runs::{RunningFile, needs_build_files_for_running, running_files_with};

/// Accepts the hunk under the cursor.
pub(crate) const ACCEPT_HUNK: &str = "review.accept_hunk";
/// Rejects the hunk under the cursor.
pub(crate) const REJECT_HUNK: &str = "review.reject_hunk";
/// Accepts every hunk of the file on screen.
pub(crate) const ACCEPT_FILE: &str = "review.accept_file";
/// Rejects every hunk of the file on screen.
pub(crate) const REJECT_FILE: &str = "review.reject_file";
/// Applies what was accepted and closes the review.
pub(crate) const FINISH: &str = "review.finish";
/// Closes the review; nothing is applied.
pub(crate) const QUIT: &str = "review.quit";
/// Moves to the next view: side by side, inline, recommended.
pub(crate) const TOGGLE_VIEW: &str = "review.toggle_view";
/// Rejects the hunk under the cursor with the reason that follows
/// (`:reviewrejecthunk {reason}`).
pub(crate) const REJECT_HUNK_BECAUSE: &str = "review.reject_hunk_because";
/// Rejects the file on screen with the reason that follows
/// (`:reviewrejectfile {reason}`).
pub(crate) const REJECT_FILE_BECAUSE: &str = "review.reject_file_because";
/// Names the pull request of the review (`:reviewtitle {title}`).
pub(crate) const SET_TITLE: &str = "review.set_title";

const fn key(keys: &'static str, action: &'static str, desc: &'static str) -> DefaultBinding {
    DefaultBinding {
        context: "normal",
        keys,
        action,
        desc,
    }
}

/// Default keys of the review: `<leader>h` is the "harness" group, and
/// each key reads as a sentence (`<leader>hah`, harness accept hunk).
pub(crate) const KEYS: &[DefaultBinding] = &[
    key("<leader>hah", ACCEPT_HUNK, "[H]arness [A]ccept [H]unk"),
    key("<leader>hrh", REJECT_HUNK, "[H]arness [R]eject [H]unk"),
    key("<leader>haf", ACCEPT_FILE, "[H]arness [A]ccept [F]ile"),
    key("<leader>hrf", REJECT_FILE, "[H]arness [R]eject [F]ile"),
    key("<leader>hf", FINISH, "[H]arness [F]inish review"),
    key("<leader>hq", QUIT, "[H]arness [Q]uit review"),
    key("<leader>htv", TOGGLE_VIEW, "[H]arness [T]oggle [V]iew"),
];

/// Which-key groups of the review keys.
pub(crate) const GROUPS: &[(&str, &str)] = &[
    ("<leader>h", "[H]arness"),
    ("<leader>ha", "[H]arness [A]ccept"),
    ("<leader>hr", "[H]arness [R]eject"),
    ("<leader>ht", "[H]arness [T]oggle"),
];

/// Told when a review key is pressed outside a review tab.
pub(super) const NO_REVIEW: &str = "No review in this tab";
/// Told when a hunk key is pressed off every changed line.
pub(super) const NO_HUNK: &str = "No change under the cursor (]c goes to the next one)";

/// Whether `id` is one of the review commands.
#[must_use]
pub(crate) fn is_review_command(id: &str) -> bool {
    KEYS.iter().any(|k| k.action == id)
        || [REJECT_HUNK_BECAUSE, REJECT_FILE_BECAUSE, SET_TITLE].contains(&id)
}

/// A review as it was when a question about it opened. An update in between
/// (decision 0050) changes what the answer would do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReviewAt {
    id: u64,
    revision: u64,
}

impl ReviewAt {
    pub(super) const fn id(self) -> u64 {
        self.id
    }
}

/// Told when the answered question was about an older state of the review.
pub(super) const REVIEW_CHANGED: &str = "The review changed meanwhile: look at it again";

/// What a review command needs from the host after it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReviewCommand {
    /// Done; show the message when there is one.
    Done(Option<String>),
    /// A rejection waits for its reason: open the command line with
    /// `prefill` (`reviewrejecthunk `) for the user to type it.
    AskReason { prefill: &'static str },
    /// Accepting the whole file waits for the user to confirm it, because
    /// `unopened` of its hunks were never under the cursor.
    ConfirmAcceptFile {
        review: ReviewAt,
        file: usize,
        path: String,
        unopened: usize,
    },
    /// Applying the review waits for the user to confirm it, because
    /// `files` were accepted and can run on their own (decision 0038), files
    /// go to the trash, unsaved changes of the user are saved too, or changes
    /// have no answer: finishing ends the review for them too.
    ConfirmFinish {
        review: ReviewAt,
        files: Vec<RunningFile>,
        /// The files that go to the trash (decision 0029).
        going: Vec<String>,
        /// The files with unsaved changes of the user (decision 0063).
        unsaved: Vec<String>,
        /// How the review was answered, after the last answer (decision 0061)
        /// and while changes have none.
        answers: Option<Tally>,
        /// Whether no key asked for the question.
        by_itself: bool,
        /// What the review can become instead of a change of the user's
        /// files (decision 0122). It leaves the computer, so this is always
        /// asked about.
        pull: Option<Box<PullRequest>>,
    },
    /// The user is done with a pull request that is only read (decision
    /// 0090): show what they think of it.
    EndReading(Box<ReadingEnd>),
}

/// How many changes of a review were accepted, rejected, and not answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    pub(crate) accepted: usize,
    pub(crate) rejected: usize,
    pub(crate) pending: usize,
}

impl Tally {
    /// The answers of `session` so far.
    pub(super) fn of(session: &ReviewSession) -> Self {
        if session.read_only {
            return Self::of_files(&session.files);
        }
        let counts = session.files.iter().map(ReviewFile::hunk_counts);
        counts.fold(Self::default(), |sum, (accepted, rejected, pending)| Self {
            accepted: sum.accepted + accepted,
            rejected: sum.rejected + rejected,
            pending: sum.pending + pending,
        })
    }
}

pub(super) const fn at(session: &ReviewSession) -> ReviewAt {
    ReviewAt {
        id: session.id,
        revision: session.revision,
    }
}

impl PluginUi {
    /// Runs review command `id` on the review in the active tab; `args` is
    /// what followed the command's name on the command line (a reason).
    pub(crate) fn review_command(
        &mut self,
        id: &str,
        args: &str,
        editor: &mut EditorState,
    ) -> ReviewCommand {
        if let Some(review) = self.review_of_map(editor) {
            return self.map_review_command((id, args), review, editor);
        }
        let Some(review) = self.reviews.in_tab(editor.active_tab_id()) else {
            return ReviewCommand::Done(Some(NO_REVIEW.to_owned()));
        };
        if let Some(refused) = self.refuse_while_sent(review) {
            return refused;
        }
        match id {
            FINISH => return self.ask_or_finish(review, editor, false),
            SET_TITLE => return self.title_review(review, args, editor),
            QUIT => {
                self.cancel_review(review, editor);
                return ReviewCommand::Done(None);
            }
            TOGGLE_VIEW => {
                let _ = self.reviews.toggle_view(editor);
                return ReviewCommand::Done(None);
            }
            ACCEPT_HUNK => return ReviewCommand::Done(self.accept_hunk_here(editor, review)),
            REJECT_HUNK | REJECT_FILE => {
                return match self.leave_out(id, editor) {
                    Some(LeftOut::Done) => ReviewCommand::Done(None),
                    Some(LeftOut::NoText) => ReviewCommand::Done(Some(NO_HUNK.to_owned())),
                    None => self.ask_reason(id, editor),
                };
            }
            REJECT_HUNK_BECAUSE | REJECT_FILE_BECAUSE => {
                let file = id == REJECT_FILE_BECAUSE;
                return ReviewCommand::Done(self.reject_because(editor, review, file, args));
            }
            _ => {}
        }
        let Some((session, view)) = self.reviews.here(editor) else {
            return ReviewCommand::Done(Some(NO_REVIEW.to_owned()));
        };
        let file = view.shown();
        let unopened = view.unopened_hunks(file, session);
        if id == ACCEPT_FILE && unopened > 0 {
            let path = session
                .files
                .get(file)
                .map(|f| f.path.display().to_string())
                .unwrap_or_default();
            return ReviewCommand::ConfirmAcceptFile {
                review: at(session),
                file,
                path,
                unopened,
            };
        }
        self.decide_file(review, file, HunkDecision::Accepted);
        ReviewCommand::Done(None)
    }

    /// Applies review `review`, or asks first: when an accepted file can run
    /// on its own or goes to the trash, when a change has no answer, when the
    /// review can become a pull request, and always `after_last`, when no key
    /// asked to finish.
    pub(super) fn ask_or_finish(
        &mut self,
        review: u64,
        editor: &mut EditorState,
        after_last: bool,
    ) -> ReviewCommand {
        // How an earlier pull request stood the last time is old by now.
        self.reviews.openers.forget_known(review);
        self.ask_again(review, editor, after_last)
    }

    /// The same, with what is known already of an earlier pull request.
    pub(super) fn ask_again(
        &mut self,
        review: u64,
        editor: &mut EditorState,
        after_last: bool,
    ) -> ReviewCommand {
        if let Some(end) = self.end_of_reading(review, after_last) {
            return ReviewCommand::EndReading(Box::new(end));
        }
        // The user's last edits count too.
        let _ = self.sync_reviews(editor);
        let pull = self.pull_request(review).map(Box::new);
        if let Some(pull) = &pull
            && let Some(wait) = self.wait_for_standing(review, pull, after_last)
        {
            return wait;
        }
        let only_there = pull.as_ref().is_some_and(|pull| pull.continued.is_some());
        if !only_there && let Some(why) = self.reviews.blocked(review, editor) {
            return ReviewCommand::Done(Some(not_applied(&why)));
        }
        let asked = self.reviews.store.get_mut(review).map(|s| {
            let tally = Some(Tally::of(s)).filter(|tally| after_last || tally.pending > 0);
            let unsaved = unsaved_files(s, editor);
            // On GitHub the whole project counts.
            let root = pull.as_ref().map_or(&*s.root, |pull| pull.to.root());
            let files = if !needs_build_files_for_running(s, root) {
                Some(running_files_with(s, root, None))
            } else if let Some(on_disk) = self.manifests.get_or_request(root) {
                Some(running_files_with(s, root, Some(on_disk)))
            } else if self.manifests.has_event_tx() {
                self.pending_finish = Some(PendingFinish {
                    review: at(s),
                    root: root.to_path_buf(),
                    after_last,
                });
                None
            } else {
                let on_disk = self.manifests.get_or_scan_sync(root);
                Some(running_files_with(s, root, Some(on_disk)))
            };
            (at(s), files, going_files(s), unsaved, tally)
        });
        match asked {
            Some((_, None, _, _, _)) => ReviewCommand::Done(Some(CHECKING_MANIFESTS.to_owned())),
            Some((review, Some(files), going, unsaved, answers))
                if !(files.is_empty() && going.is_empty() && unsaved.is_empty())
                    || answers.is_some()
                    || pull.is_some() =>
            {
                ReviewCommand::ConfirmFinish {
                    review,
                    files,
                    going,
                    unsaved,
                    answers,
                    by_itself: after_last,
                    pull,
                }
            }
            _ => ReviewCommand::Done(self.finish_review(review, editor)),
        }
    }

    /// Finishes the review of a question the user said yes to. Returns the
    /// message to show when it can't.
    pub(crate) fn confirm_finish(
        &mut self,
        review: ReviewAt,
        editor: &mut EditorState,
    ) -> Option<String> {
        let _ = self.sync_reviews(editor);
        if !self.is_current(review) {
            return Some(REVIEW_CHANGED.to_owned());
        }
        self.finish_review(review.id, editor)
    }

    pub(super) fn is_current(&self, review: ReviewAt) -> bool {
        let mut sessions = self.reviews.store().sessions().iter();
        sessions.any(|s| at(s) == review)
    }

    /// Accepts every hunk of file `file` of review `review`, after the user
    /// confirmed it. Returns the message to show when it can't.
    pub(crate) fn accept_review_file(&mut self, review: ReviewAt, file: usize) -> Option<String> {
        if !self.is_current(review) {
            return Some(REVIEW_CHANGED.to_owned());
        }
        self.decide_file(review.id, file, HunkDecision::Accepted);
        None
    }

    /// `]c` / `[c` in the inline view, and at the last / first change of a file in a review tab go
    /// on to the first change of the next file with changes, or the last
    /// change of the previous one. Returns whether it moved.
    pub(crate) fn review_step_file(&mut self, editor: &mut EditorState, forward: bool) -> bool {
        let Some((session, view)) = self.reviews.here(editor) else {
            return false;
        };
        let (review, shown) = (session.id, view.shown());
        if let Some(hunk) = view.inline_step(editor, session, forward) {
            self.reviews.show(editor, review, shown, Some(hunk));
            return true;
        }
        let has_hunks = |i: &usize| session.files.get(*i).is_some_and(|f| !f.hunks.is_empty());
        let target = if forward {
            (shown + 1..session.files.len()).find(has_hunks)
        } else {
            (0..shown).rev().find(has_hunks)
        };
        let Some(file) = target else {
            return false;
        };
        let hunk = if forward {
            0
        } else {
            session.files[file].hunks.len() - 1
        };
        self.reviews.show(editor, review, file, Some(hunk));
        true
    }

    fn accept_hunk_here(&mut self, editor: &EditorState, review: u64) -> Option<String> {
        let under_cursor = self
            .reviews
            .here(editor)
            .and_then(|(session, view)| view.hunk_under_cursor(editor, session));
        let Some((file, hunk)) = under_cursor else {
            return Some(NO_HUNK.to_owned());
        };
        if let Some(session) = self.reviews.store.get_mut(review)
            && session.select(file, hunk)
        {
            session.accept_hunk();
            self.clear_pending_finish(review);
        }
        None
    }

    fn decide_file(&mut self, review: u64, file: usize, decision: HunkDecision) {
        if let Some(f) = self
            .reviews
            .store
            .get_mut(review)
            .and_then(|s| s.files.get_mut(file))
        {
            f.hunks.iter_mut().for_each(|h| h.decision = decision);
            f.reasons.clear();
            self.clear_pending_finish(review);
        }
    }

    /// Finishes review `id`: applies the accepted hunks and queues
    /// `review/resolved`. Returns the message to show when it cannot apply.
    pub(crate) fn finish_review(&mut self, id: u64, editor: &mut EditorState) -> Option<String> {
        let back = self.back_from_map(id, editor);
        match self.reviews.finish(id, editor) {
            Ok(resolved) => {
                self.invalidate_manifest_paths(&resolved.params.applied);
                self.resolved.push(resolved);
                leave_ended_map(back, editor);
                self.evict_unused_manifests();
                None
            }
            Err(err) => Some(not_applied(&err)),
        }
    }

    /// Cancels review `id`: nothing is applied.
    pub(crate) fn cancel_review(&mut self, id: u64, editor: &mut EditorState) {
        self.clear_pending_finish(id);
        let back = self.back_from_map(id, editor);
        self.resolved.extend(self.reviews.cancel(id, editor));
        leave_ended_map(back, editor);
        self.evict_unused_manifests();
    }

    pub(super) fn clear_pending_finish(&mut self, review: u64) {
        if self
            .pending_finish
            .as_ref()
            .is_some_and(|pending| pending.review.id() == review)
        {
            self.pending_finish = None;
        }
    }
}
