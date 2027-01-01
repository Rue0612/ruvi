//! The title and the description that the user gives the pull request of a
//! review, in place of its plugin's (decision 0164).

use ruvi_core::editor::EditorState;

use super::PluginUi;
use super::review_actions::{ReviewAt, ReviewCommand};
use super::review_pull::{body_of, one_line};

/// Told when the title is empty.
pub(super) const NEEDS_TITLE: &str = "A pull request needs a title: type it after the command";

/// What the user wrote for a pull request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct PullText {
    pub(super) title: Option<String>,
    /// The description, and the plugin's that it was made of.
    pub(super) body: Option<(String, String)>,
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
        self.reviews.texts.entry(review).or_default().title = Some(title);
        self.ask_again(review, editor, false)
    }

    /// The title and the description of the pull request of `review` as one
    /// text to edit, as Git has them in a commit, and the plugin's
    /// description. `None` once the review is another one.
    pub(crate) fn text_to_edit(&self, review: ReviewAt) -> Option<(String, String)> {
        if !self.is_current(review) {
            return None;
        }
        let pull = self.pull_request(review.id())?;
        let planned = self.planned_body(review.id())?;
        let text = format!("{}\n\n{}", pull.title, pull.body);
        Some((format!("{}\n", text.trim_end()), planned))
    }

    /// Asks about the end of `review` again. `written` is the text of its pull
    /// request and the description it was made of; `None` when the user left
    /// it as it was.
    pub(crate) fn text_edited(
        &mut self,
        review: ReviewAt,
        written: Option<(&str, String)>,
        editor: &mut EditorState,
    ) -> ReviewCommand {
        let id = review.id();
        if let Some((typed, of)) = written {
            let typed = typed.trim_start();
            let (title, body) = typed.split_once('\n').unwrap_or((typed, ""));
            let body = body.trim_start_matches('\n').trim_end();
            let body = (body != of.trim_end()).then(|| (body.to_owned(), of));
            self.reviews.forget_ended();
            // Without a title the plugin's is there again.
            let title = one_line(title);
            self.reviews.texts.insert(id, PullText { title, body });
        }
        self.ask_again(id, editor, true)
    }

    /// The description of the pull request of review `id` without the user's.
    fn planned_body(&self, id: u64) -> Option<String> {
        let mut sessions = self.reviews.store().sessions().iter();
        let plan = self.reviews.plans.get(&id)?;
        Some(body_of(sessions.find(|s| s.id == id)?, &plan.body))
    }
}

#[cfg(test)]
#[path = "review_text_tests.rs"]
mod tests;
