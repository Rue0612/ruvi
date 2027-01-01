//! The title and the description that the user gives the pull request of a
//! review, in place of its plugin's (decision 0164).

use ruvi_core::editor::EditorState;
use ruvi_core::pull_request::Change;

use super::PluginUi;
use super::review_actions::{ReviewAt, ReviewCommand};
use super::review_pull::{one_line, planned};

/// Told when the title is empty.
pub(super) const NEEDS_TITLE: &str = "A pull request needs a title: type it after the command";

/// What the user wrote for a pull request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PullText {
    pub(super) title: Option<Written>,
    pub(super) body: Option<Written>,
}

/// A text of the user, and what the pull request was when they wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Written {
    pub(super) text: String,
    of: Planned,
}

/// A pull request without what the user wrote for it: what its plugin says,
/// and the code that the user accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    pub(super) title: Option<String>,
    pub(super) body: String,
    pub(super) changes: Vec<Change>,
}

impl PullText {
    /// Whether the user wrote some of it for another pull request than `now`.
    pub(super) fn is_older_than(&self, now: &Planned) -> bool {
        let mut written = self.title.iter().chain(&self.body);
        written.any(|written| written.of != *now)
    }
}

impl PluginUi {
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
        if let Some(of) = self.planned(review) {
            let text = self.reviews.texts.entry(review).or_default();
            text.title = Some(Written { text: title, of });
        }
        self.ask_again(review, editor, false)
    }

    /// The title and the description of the pull request of `review` as one
    /// text to edit, as Git has them in a commit, and what they are for.
    /// `None` once the review is another one.
    pub(crate) fn text_to_edit(&self, review: ReviewAt) -> Option<(String, Planned)> {
        if !self.is_current(review) {
            return None;
        }
        let pull = self.pull_request(review.id())?;
        let planned = self.planned(review.id())?;
        let text = format!("{}\n\n{}", pull.title, pull.body);
        Some((format!("{}\n", text.trim_end()), planned))
    }

    /// Asks about the end of `review` again. `written` is the text of its pull
    /// request and what it was made for; `None` when the user left
    /// it as it was.
    pub(crate) fn text_edited(
        &mut self,
        review: ReviewAt,
        written: Option<(&str, Planned)>,
        editor: &mut EditorState,
    ) -> ReviewCommand {
        let id = review.id();
        if let Some((typed, of)) = written {
            let typed = typed.trim_start();
            let (title, body) = typed.split_once('\n').unwrap_or((typed, ""));
            let body = body.trim_start_matches('\n').trim_end();
            // Without a title the plugin's is there again.
            let title = one_line(title).filter(|title| of.title.as_ref() != Some(title));
            let title = title.map(|text| Written {
                text,
                of: of.clone(),
            });
            let body = (body != of.body.trim_end()).then(|| body.to_owned());
            let body = body.map(|text| Written { text, of });
            self.reviews.forget_ended();
            self.reviews.texts.insert(id, PullText { title, body });
        }
        self.ask_again(id, editor, true)
    }

    /// The pull request of review `id` without what the user wrote.
    fn planned(&self, id: u64) -> Option<Planned> {
        let mut sessions = self.reviews.store().sessions().iter();
        let plan = self.reviews.plans.get(&id).cloned().unwrap_or_default();
        Some(planned(sessions.find(|s| s.id == id)?, &plan))
    }
}

#[cfg(test)]
#[path = "review_text_tests.rs"]
mod tests;
