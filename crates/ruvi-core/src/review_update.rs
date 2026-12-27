//! A review whose files changed while it was open: it takes a new proposal
//! and keeps what the user already did (decision 0050).

use std::collections::HashMap;

use super::{HunkDecision, ReviewFile, ReviewHunk};
use crate::diff::{DiffHunk, compute_hunks};

/// The base lines a hunk covers: the first (0-based) and how many.
pub type BaseLines = (usize, usize);

/// What a hunk does: the lines it takes, the lines it puts, and whether it
/// reaches the end of a text that ends without a new line.
type HunkText<'a> = (&'a [String], &'a [String], (bool, bool));

impl ReviewFile {
    /// Brings to this file, proposed again, what the user did to `old`, the
    /// same file before:
    /// - Their edits of the proposal. Where the new proposal changes the same
    ///   lines, theirs stay.
    /// - Their decision and reason on each hunk that still does the same. Any
    ///   other hunk waits for them again.
    ///
    /// An answer to a deletion is no answer to other text, or the other way
    /// round.
    ///
    /// Returns the base lines of each hunk that still does the same, in
    /// `old` and here.
    pub fn take_over(&mut self, old: &Self) -> Vec<(BaseLines, BaseLines)> {
        if self.deletes() != old.deletes() {
            return Vec::new();
        }
        let edited = old.after_text();
        if edited != old.proposed {
            self.set_after_text(&with_edits(&old.proposed, &edited, &self.proposed));
        }
        let mut same = Vec::new();
        for (from, to) in same_hunks(old, self) {
            let (lines, decision) = (base_lines(&old.hunks[from]), old.hunks[from].decision);
            let now = base_lines(&self.hunks[to]);
            self.hunks[to].decision = decision;
            if decision == HunkDecision::Rejected
                && let Some(reason) = old.reasons.get(&lines)
            {
                self.reasons.insert(now, reason.clone());
            }
            same.push((lines, now));
        }
        same
    }

    fn hunk_text(&self, hunk: &ReviewHunk) -> HunkText<'_> {
        let d = hunk.diff;
        let (old_end, new_end) = (d.old_start + d.old_count, d.new_start + d.new_count);
        let cut = |end: usize, lines: &[String], newline: bool| end == lines.len() && !newline;
        (
            &self.before_lines[d.old_start..old_end],
            &self.after_lines[d.new_start..new_end],
            (
                cut(old_end, &self.before_lines, self.trailing_nl.0),
                cut(new_end, &self.after_lines, self.trailing_nl.1),
            ),
        )
    }
}

fn base_lines(hunk: &ReviewHunk) -> BaseLines {
    (hunk.diff.old_start, hunk.diff.old_count)
}

/// The hunks of `old` and `new` that do the same, as pairs of indices. Equal
/// hunks pair up in order, and only when there are as many as before:
/// otherwise nobody can tell which one the user decided on.
fn same_hunks(old: &ReviewFile, new: &ReviewFile) -> Vec<(usize, usize)> {
    let mut by_text: HashMap<HunkText<'_>, (Vec<usize>, Vec<usize>)> = HashMap::new();
    for (i, hunk) in old.hunks.iter().enumerate() {
        by_text.entry(old.hunk_text(hunk)).or_default().0.push(i);
    }
    for (i, hunk) in new.hunks.iter().enumerate() {
        by_text.entry(new.hunk_text(hunk)).or_default().1.push(i);
    }
    let paired = by_text.into_values().filter(|(a, b)| a.len() == b.len());
    paired.flat_map(|(a, b)| a.into_iter().zip(b)).collect()
}

/// `fresh` with the user's edits, which turned `proposed` into `edited`.
/// Where both changed the same lines, the user's text stays.
fn with_edits(proposed: &str, edited: &str, fresh: &str) -> String {
    let overlap = |a: &DiffHunk, b: &DiffHunk| {
        a.old_start < b.old_start + b.old_count && b.old_start < a.old_start + a.old_count
    };
    let mine = compute_hunks(proposed, edited);
    let theirs = compute_hunks(proposed, fresh);
    let theirs = theirs
        .into_iter()
        .filter(|t| !mine.iter().any(|m| overlap(m, t)))
        .map(|hunk| (hunk, fresh));
    let mut changes: Vec<(DiffHunk, &str)> = theirs.collect();
    changes.extend(mine.iter().map(|hunk| (*hunk, edited)));
    // Lines added before a line go before what replaces it.
    changes.sort_by_key(|(hunk, _)| (hunk.old_start, hunk.old_count));

    let lines = |text: &str, start: usize, count: usize| -> String {
        text.split_inclusive('\n').skip(start).take(count).collect()
    };
    let (mut merged, mut at) = (String::new(), 0);
    for (hunk, text) in changes {
        merged += &lines(proposed, at, hunk.old_start - at);
        merged += &lines(text, hunk.new_start, hunk.new_count);
        at = hunk.old_start + hunk.old_count;
    }
    merged + &lines(proposed, at, usize::MAX)
}

#[cfg(test)]
#[path = "review_update_tests.rs"]
mod tests;
