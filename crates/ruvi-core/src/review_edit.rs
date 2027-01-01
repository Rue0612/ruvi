//! A review whose proposed text the user edits (decision 0031): the hunks
//! follow the edits, and the hunk under a row of either side.

use std::collections::BTreeMap;

use super::{HunkDecision, ReviewFile, ReviewHunk, ReviewSession};
use crate::diff::compute_hunks;

/// Most characters a rejection reason keeps; the rest is cut.
pub const MAX_REASON_CHARS: usize = 1000;

/// A rejection reason as typed, made safe to keep and to send: control
/// characters dropped, blank ends trimmed, cut at [`MAX_REASON_CHARS`].
/// `None` when nothing is left, because a rejection needs a reason.
#[must_use]
pub fn clean_reason(typed: &str) -> Option<String> {
    let cleaned: String = typed
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let reason: String = cleaned.trim().chars().take(MAX_REASON_CHARS).collect();
    (!reason.is_empty()).then_some(reason)
}

/// One side of a review diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiffSide {
    /// The text before the change (the user's file when it was proposed).
    Base,
    /// The proposed text, which the user may edit.
    Proposed,
}

impl ReviewFile {
    /// Replaces the proposed text with `after` (the user edited it) and
    /// computes the hunks again. A hunk keeps its decision when it still
    /// covers the same lines of the base text; any other hunk is pending,
    /// so nothing the user has not decided on is ever applied.
    ///
    /// A file the change deletes has no proposed text to edit.
    pub fn set_after_text(&mut self, after: &str) {
        if self.deletes() {
            return;
        }
        let decided: BTreeMap<(usize, usize), HunkDecision> = self
            .hunks
            .iter()
            .map(|h| ((h.diff.old_start, h.diff.old_count), h.decision))
            .collect();
        let before = self.before_text();
        self.edits += 1;
        self.after_lines = after.lines().map(str::to_owned).collect();
        self.trailing_nl.1 = after.ends_with('\n');
        let hunks: Vec<ReviewHunk> = compute_hunks(&before, after)
            .into_iter()
            .map(|diff| ReviewHunk {
                diff,
                decision: decided
                    .get(&(diff.old_start, diff.old_count))
                    .copied()
                    .unwrap_or_default(),
            })
            .collect();
        let kept = |range: &(usize, usize)| {
            hunks
                .iter()
                .any(|h| (h.diff.old_start, h.diff.old_count) == *range)
        };
        self.reasons.retain(|range, _| kept(range));
        self.hunks = hunks;
    }

    /// Whether the text is the one the plugin sent, without edits of the user.
    #[must_use]
    pub fn is_as_proposed(&self) -> bool {
        self.after_text() == self.proposed
    }

    /// How many times the user changed the proposed text.
    #[must_use]
    pub const fn edits(&self) -> u64 {
        self.edits
    }

    /// Decides hunk `hunk`, with the reason of a rejection.
    pub fn decide(&mut self, hunk: usize, decision: HunkDecision, reason: Option<String>) {
        let Some(h) = self.hunks.get_mut(hunk) else {
            return;
        };
        h.decision = decision;
        let range = (h.diff.old_start, h.diff.old_count);
        match reason {
            Some(reason) => self.reasons.insert(range, reason),
            None => self.reasons.remove(&range),
        };
    }

    /// The text before the change, as it was proposed.
    #[must_use]
    pub fn before_text(&self) -> String {
        join_lines(&self.before_lines, self.trailing_nl.0)
    }

    /// The proposed text, with the user's edits.
    #[must_use]
    pub fn after_text(&self) -> String {
        join_lines(&self.after_lines, self.trailing_nl.1)
    }

    /// The hunk that row `row` (0-based) of `side` belongs to. A hunk that
    /// has no line on that side (a pure insertion seen from the base, a pure
    /// deletion seen from the proposal) belongs to the row it sits before.
    #[must_use]
    pub fn hunk_at_row(&self, side: DiffSide, row: usize) -> Option<usize> {
        let range = |h: &ReviewHunk| match side {
            DiffSide::Base => (h.diff.old_start, h.diff.old_count),
            DiffSide::Proposed => (h.diff.new_start, h.diff.new_count),
        };
        let inside = self.hunks.iter().position(|h| {
            let (start, count) = range(h);
            row >= start && row < start + count
        });
        inside.or_else(|| {
            self.hunks.iter().position(|h| {
                let (start, count) = range(h);
                count == 0 && row == start
            })
        })
    }

    /// The hunks that touch rows `first..=last` (0-based) of `side`
    /// (decision 0028). One with no line on that side counts as the row it
    /// sits before.
    #[must_use]
    pub fn hunks_on(&self, side: DiffSide, first: usize, last: usize) -> Vec<usize> {
        let touches = |h: &ReviewHunk| {
            let (start, count) = match side {
                DiffSide::Base => (h.diff.old_start, h.diff.old_count),
                DiffSide::Proposed => (h.diff.new_start, h.diff.new_count),
            };
            start <= last && first < start + count.max(1)
        };
        let hunks = self.hunks.iter().enumerate();
        hunks.filter(|(_, h)| touches(h)).map(|(i, _)| i).collect()
    }

    /// The first row (0-based) of hunk `hunk` on `side`.
    #[must_use]
    pub fn hunk_row(&self, side: DiffSide, hunk: usize) -> Option<usize> {
        let h = self.hunks.get(hunk)?;
        Some(match side {
            DiffSide::Base => h.diff.old_start,
            DiffSide::Proposed => h.diff.new_start,
        })
    }
}

impl ReviewSession {
    /// Rejects the active hunk because of `reason` (already cleaned with
    /// [`clean_reason`]). Returns `false` when there is no active hunk.
    pub fn reject_hunk_because(&mut self, reason: String) -> bool {
        if !self.reject_hunk() {
            return false;
        }
        let file = &mut self.files[self.active_file];
        let d = file.hunks[self.active_hunk].diff;
        file.reasons.insert((d.old_start, d.old_count), reason);
        true
    }

    /// Rejects every hunk of the active file because of `reason`.
    pub fn reject_file_because(&mut self, reason: &str) {
        self.reject_file();
        if let Some(file) = self.files.get_mut(self.active_file) {
            let ranges: Vec<_> = file
                .hunks
                .iter()
                .map(|h| (h.diff.old_start, h.diff.old_count))
                .collect();
            for range in ranges {
                file.reasons.insert(range, reason.to_owned());
            }
        }
    }

    /// Why hunk `hunk` of file `file` was rejected, when it was.
    #[must_use]
    pub fn reason_of(&self, file: usize, hunk: usize) -> Option<&str> {
        let f = self.files.get(file)?;
        let h = f.hunks.get(hunk)?;
        f.reasons
            .get(&(h.diff.old_start, h.diff.old_count))
            .map(String::as_str)
    }
}

fn join_lines(lines: &[String], trailing_newline: bool) -> String {
    let mut text = lines.join("\n");
    if trailing_newline && !lines.is_empty() {
        text.push('\n');
    }
    text
}
