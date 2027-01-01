//! What the user thinks of a pull request once they read it (decision 0090).

use std::fmt::Write as _;

use ruvi_core::review::{HunkDecision, ReviewFile};

use super::review_actions::Tally;

/// Characters of a commit's name that tell it from the others.
const SHORT_COMMIT: usize = 7;

/// What the user thinks of a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReadingEnd {
    pub(crate) number: u32,
    pub(crate) page: String,
    pub(super) commit: String,
    /// Its files, or its steps, by answer.
    pub(crate) tally: Tally,
    /// What [`Self::tally`] counts.
    pub(crate) unit: &'static str,
    /// Where a change is needed (`path:line`), and why.
    pub(crate) notes: Vec<(String, String)>,
    /// Whether it shows by itself after the last answer.
    pub(crate) after_last: bool,
}

impl ReadingEnd {
    /// The notes, to paste where the author reads.
    pub(crate) fn text(&self) -> String {
        let commit = self.commit.get(..SHORT_COMMIT).unwrap_or(&self.commit);
        let mut text = format!("Notes on {} at {commit}:\n\n", self.page);
        for (place, why) in &self.notes {
            let _ = writeln!(text, "- `{place}`: {why}");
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
