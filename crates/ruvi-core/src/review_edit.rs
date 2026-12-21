//! A review whose proposed text the user edits (decision 0031): the hunks
//! follow the edits, and the hunk under a row of either side.

use std::collections::BTreeMap;

use super::{HunkDecision, ReviewFile, ReviewHunk};
use crate::diff::compute_hunks;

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
    pub fn set_after_text(&mut self, after: &str) {
        let decided: BTreeMap<(usize, usize), HunkDecision> = self
            .hunks
            .iter()
            .map(|h| ((h.diff.old_start, h.diff.old_count), h.decision))
            .collect();
        let before = self.before_text();
        self.after_lines = after.lines().map(str::to_owned).collect();
        self.trailing_nl.1 = after.ends_with('\n');
        self.hunks = compute_hunks(&before, after)
            .into_iter()
            .map(|diff| ReviewHunk {
                diff,
                decision: decided
                    .get(&(diff.old_start, diff.old_count))
                    .copied()
                    .unwrap_or_default(),
            })
            .collect();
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

fn join_lines(lines: &[String], trailing_newline: bool) -> String {
    let mut text = lines.join("\n");
    if trailing_newline && !lines.is_empty() {
        text.push('\n');
    }
    text
}
