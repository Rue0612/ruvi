//! What the user thinks of a pull request once they read it (decision 0090).

use std::fmt::Write as _;

use ruvi_core::review::{HunkDecision, ReviewFile};

use super::confirm::sanitize_line;
use super::host_ui::PluginUi;
use super::pull_comment::CommentWay;
use super::review_actions::Tally;

/// Characters of a commit's name that tell it from the others.
const SHORT_COMMIT: usize = 7;

/// What the user thinks of a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReadingEnd {
    /// `owner/name` on GitHub.
    pub(crate) repository: String,
    pub(crate) number: u32,
    pub(crate) page: String,
    pub(crate) commit: String,
    /// Its files, or its steps, by answer.
    pub(crate) tally: Tally,
    /// What [`Self::tally`] counts.
    pub(crate) unit: &'static str,
    /// Where a change is needed (`path:line`), and why.
    pub(crate) notes: Vec<(String, String)>,
    /// Whether it shows by itself after the last answer.
    pub(crate) after_last: bool,
    /// How the notes can go to GitHub.
    pub(crate) comment_way: CommentWay,
}

impl ReadingEnd {
    /// The notes, to paste where the author reads.
    pub(crate) fn text(&self) -> String {
        format!(
            "Notes on {} at {}:\n\n{}",
            self.page,
            self.short_commit(),
            self.list()
        )
    }

    /// The same, as a comment on the pull request.
    pub(crate) fn comment(&self) -> String {
        format!(
            "Notes from reading {} in Ruvi:\n\n{}",
            self.short_commit(),
            self.list()
        )
    }

    fn short_commit(&self) -> &str {
        self.commit.get(..SHORT_COMMIT).unwrap_or(&self.commit)
    }

    fn list(&self) -> String {
        let mut text = String::new();
        for (place, why) in &self.notes {
            let _ = writeln!(text, "- {}: {why}", as_code(place));
        }
        match self.tally.pending {
            0 => {}
            n => {
                let s = if n == 1 { "" } else { "s" };
                let _ = writeln!(text, "\nNot read yet: {n} {}{s}.", self.unit);
            }
        }
        text
    }
}

impl PluginUi {
    /// What the user thinks of the pull request that review `id` reads.
    pub(super) fn end_of_reading(&self, id: u64, after_last: bool) -> Option<ReadingEnd> {
        let reading = self.reviews.reading(id)?;
        let session = self
            .reviews
            .store()
            .sessions()
            .iter()
            .find(|s| s.id == id)?;
        let files = reading.files.iter().zip(&session.files);
        let mut end = ReadingEnd {
            repository: reading.repository.clone(),
            number: reading.number,
            page: reading.page.clone(),
            commit: reading.commit.clone(),
            tally: self.reviews.tally(id),
            unit: self.reviews.unit(id),
            notes: files
                .flat_map(|(facts, file)| notes_of(&facts.path, file))
                .collect(),
            after_last,
            comment_way: CommentWay::Nobody,
        };
        let (repository, comment) = (&reading.repository, end.comment());
        end.comment_way = (self.reviews).comment_way(repository, end.number, &comment);
        Some(end)
    }
}

/// `place` as code in Markdown. A stranger chose its path, which could end the
/// code and go on as a link or a mention.
fn as_code(place: &str) -> String {
    let place = sanitize_line(place);
    let longest = place.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    if longest == 0 {
        return format!("`{place}`");
    }
    let fence = "`".repeat(longest + 1);
    format!("{fence} {place} {fence}")
}

/// Where a change is needed in `file`, and why: one note for each reason.
pub(super) fn notes_of(path: &str, file: &ReviewFile) -> Vec<(String, String)> {
    let mut notes: Vec<(String, String)> = Vec::new();
    for hunk in &file.hunks {
        let diff = hunk.diff;
        let why = file.reasons.get(&(diff.old_start, diff.old_count));
        let Some(why) = why.filter(|_| hunk.decision == HunkDecision::Rejected) else {
            continue;
        };
        if !notes.iter().any(|(_, known)| known == why) {
            let line = if file.deletes() {
                diff.old_start
            } else {
                diff.new_start
            };
            notes.push((format!("{path}:{}", line + 1), why.clone()));
        }
    }
    notes
}
