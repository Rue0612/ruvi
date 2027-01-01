//! The colors of names by what the language server says they are (LSP's
//! semantic tokens).
//!
//! The grammar reads only the file, so it guesses whether a name is a type, a
//! module or a variable. The buffer keeps the server's answer anchored while
//! the text changes, and the snapshot paints it over the grammar's colors, in
//! open lines and in the line of a closed fold alike.

use std::ops::Range;

use crate::coords::ByteIdx;
use crate::highlight::{HighlightGroup, RowHighlights};
use crate::tx::{ChangeSet, Edit};

/// A name in the text, and its color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorSpan {
    /// The bytes of the name, all in one line.
    pub bytes: Range<usize>,
    /// What the server says it is.
    pub group: HighlightGroup,
}

/// The server's colors of one buffer.
#[derive(Clone, Debug, Default)]
pub struct ServerColors {
    /// Sorted and disjoint.
    spans: Vec<ColorSpan>,
}

impl ServerColors {
    /// The names, sorted by position; no two overlap.
    #[must_use]
    pub fn spans(&self) -> &[ColorSpan] {
        &self.spans
    }

    /// Puts `new` in the place of every name that touches `range`. Returns
    /// whether that changed anything.
    pub(crate) fn replace_in(&mut self, range: &Range<usize>, mut new: Vec<ColorSpan>) -> bool {
        new.retain(|s| {
            s.bytes.start < s.bytes.end && range.start <= s.bytes.start && s.bytes.end <= range.end
        });
        new.sort_by_key(|s| s.bytes.start);
        let mut free_from = 0;
        new.retain(|s| {
            let free = s.bytes.start >= free_from;
            if free {
                free_from = s.bytes.end;
            }
            free
        });
        let old = touching(&self.spans, range, |s| s.bytes.clone());
        if self.spans[old.clone()] == new {
            return false;
        }
        self.spans.splice(old, new);
        true
    }

    /// Forgets every name; returns whether there was one.
    pub(crate) fn clear(&mut self) -> bool {
        let had = !self.spans.is_empty();
        self.spans.clear();
        had
    }

    /// Carries the names over `changes`. One whose letters change goes: the
    /// server has not said yet what the new name is.
    pub(crate) fn apply(&mut self, changes: &ChangeSet) {
        let edits = changes.edits();
        let (mut next, mut added, mut removed) = (0, 0, 0);
        self.spans.retain_mut(|span| {
            let Range { start, end } = span.bytes;
            let mut grew = false;
            while let Some(edit) = edits.get(next).filter(|e| e.old_end.0 <= start) {
                added += edit.replacement.len();
                removed += edit.old_end.0 - edit.start.0;
                grew = edit.old_end.0 == start && edit.replacement.ends_with(is_name_char);
                next += 1;
            }
            if grew || edits.get(next).is_some_and(|e| changes_name(e, end)) {
                return false;
            }
            span.bytes = start + added - removed..end + added - removed;
            true
        });
    }

    /// Paints the names of the row at `row` (its bytes in the text) over
    /// `colors`, what the grammar found there.
    pub(crate) fn paint(&self, row: &Range<usize>, colors: &mut RowHighlights) {
        let names: RowHighlights = self.spans[touching(&self.spans, row, |s| s.bytes.clone())]
            .iter()
            .map(|s| {
                let start = s.bytes.start.max(row.start) - row.start;
                (start, s.bytes.end.min(row.end) - row.start, s.group)
            })
            .filter(|&(start, end, group)| {
                colors[touching(colors, &(start..end), |&(s, e, _)| s..e)]
                    .iter()
                    .all(|(_, _, found)| found.yields_to(group))
            })
            .collect();
        if names.is_empty() {
            return;
        }
        let mut painted = Vec::with_capacity(colors.len() + names.len());
        for &(start, end, group) in colors.iter() {
            let mut from = start;
            for &(name_start, name_end, _) in
                &names[touching(&names, &(start..end), |&(s, e, _)| s..e)]
            {
                if from < name_start {
                    painted.push((from, name_start, group));
                }
                from = name_end;
            }
            if from < end {
                painted.push((from, end, group));
            }
        }
        painted.extend(names);
        painted.sort_unstable_by_key(|&(start, ..)| start);
        *colors = painted;
    }
}

/// Which of the sorted, disjoint `spans` share a byte with `range`.
fn touching<T>(
    spans: &[T],
    range: &Range<usize>,
    bytes: impl Fn(&T) -> Range<usize>,
) -> Range<usize> {
    let from = spans.partition_point(|s| bytes(s).end <= range.start);
    let to = spans.partition_point(|s| bytes(s).start < range.end);
    from..to.max(from)
}

/// Whether `edit`, which ends after the start of a name that ends at `end`,
/// changes its letters or adds some to it.
fn changes_name(edit: &Edit, end: usize) -> bool {
    edit.start < ByteIdx(end)
        || (edit.start == ByteIdx(end) && edit.replacement.starts_with(is_name_char))
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
#[path = "server_colors_tests.rs"]
mod tests;
