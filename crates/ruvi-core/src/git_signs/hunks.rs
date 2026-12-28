//! Which changes a command is about, and the edits that carry them from one
//! text to the other: from the buffer to the index (stage), or back (reset).

use std::ops::Range;

use super::{BOM, with_unix_breaks};
use crate::diff::{DiffHunk, compute_hunks};

/// The changes a command is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitPick {
    /// The change on this buffer row.
    Hunk(usize),
    /// What changed on the rows from the first to the last, which may be
    /// only a part of a change.
    Rows(usize, usize),
    /// Every change of the buffer.
    All,
}

/// Lines of the index and the lines of the buffer that replace them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) indexed: Range<usize>,
    pub(crate) buffer: Range<usize>,
}

impl Change {
    /// The rows whose sign shows this change: a deletion has the row above.
    fn rows(&self) -> Range<usize> {
        if self.buffer.is_empty() {
            let row = self.buffer.start.saturating_sub(1);
            row..row + 1
        } else {
            self.buffer.clone()
        }
    }

    /// The part of the change on the rows from `first` to `last`. A changed
    /// line goes with the indexed one it replaces, and the last changed line
    /// also with those that have no counterpart.
    fn on_rows(&self, first: usize, last: usize) -> Option<Self> {
        let rows = self.rows();
        if last < rows.start || first >= rows.end {
            return None;
        }
        if self.buffer.is_empty() {
            return Some(self.clone());
        }
        let start = first.max(rows.start);
        let end = (last + 1).min(rows.end);
        let line_of = |row: usize| (self.indexed.start + row - rows.start).min(self.indexed.end);
        let indexed_end = if end == rows.end {
            self.indexed.end
        } else {
            line_of(end)
        };
        Some(Self {
            indexed: line_of(start)..indexed_end,
            buffer: start..end,
        })
    }
}

impl From<DiffHunk> for Change {
    fn from(hunk: DiffHunk) -> Self {
        Self {
            indexed: hunk.old_start..hunk.old_start + hunk.old_count,
            buffer: hunk.new_start..hunk.new_start + hunk.new_count,
        }
    }
}

/// Every change between the texts, in order.
pub(crate) fn changes(indexed: &str, buffer: &str) -> Vec<Change> {
    let hunks = compute_hunks(&with_unix_breaks(indexed), &with_unix_breaks(buffer));
    hunks.into_iter().map(Change::from).collect()
}

/// Which of `changes` (or parts of them) `pick` is about.
pub(crate) fn picked(changes: &[Change], pick: GitPick) -> Vec<Change> {
    match pick {
        GitPick::All => changes.to_vec(),
        GitPick::Hunk(row) => {
            let at = changes.iter().find(|change| change.rows().contains(&row));
            at.cloned().into_iter().collect()
        }
        GitPick::Rows(first, last) => changes
            .iter()
            .filter_map(|change| change.on_rows(first, last))
            .collect(),
    }
}

/// The line breaks of a text, if it has one kind only.
pub(super) fn only_break(text: &str) -> Option<&'static str> {
    let mut breaks = Lines::new(text)
        .spans
        .into_iter()
        .map(|line| &text[line.content_end..line.end])
        .filter(|end| !end.is_empty());
    let first = breaks.next()?;
    let kind = ["\n", "\r\n"].into_iter().find(|kind| *kind == first)?;
    breaks.all(|end| end == kind).then_some(kind)
}

/// Where a line is in its text.
struct Span {
    start: usize,
    content_end: usize,
    end: usize,
}

/// The lines of a text, counted as [`with_unix_breaks`] and the diff do.
pub(crate) struct Lines<'a> {
    text: &'a str,
    spans: Vec<Span>,
}

impl<'a> Lines<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let bytes = text.as_bytes();
        let mut spans = Vec::new();
        let mut start = if text.starts_with(BOM) {
            BOM.len_utf8()
        } else {
            0
        };
        while start < bytes.len() {
            let at = bytes[start..]
                .iter()
                .position(|b| matches!(b, b'\n' | b'\r'));
            let content_end = at.map_or(bytes.len(), |at| start + at);
            let end = match (bytes.get(content_end), bytes.get(content_end + 1)) {
                (Some(b'\r'), Some(b'\n')) => content_end + 2,
                (Some(_), _) => content_end + 1,
                (None, _) => content_end,
            };
            spans.push(Span {
                start,
                content_end,
                end,
            });
            start = end;
        }
        Self { text, spans }
    }

    /// The lines `rows`, without their breaks.
    pub(crate) fn contents(&self, rows: Range<usize>) -> impl Iterator<Item = &'a str> {
        let text = self.text;
        self.spans[rows]
            .iter()
            .map(move |line| &text[line.start..line.content_end])
    }

    /// The bytes the lines `rows` take.
    fn bytes(&self, rows: &Range<usize>) -> Range<usize> {
        let at = |row: usize| {
            self.spans
                .get(row)
                .map_or(self.text.len(), |line| line.start)
        };
        at(rows.start)..at(rows.end)
    }

    /// The lines `rows` with `eol` as their break, or their own without one.
    /// A last line with no break keeps none.
    fn with_breaks(&self, rows: Range<usize>, eol: Option<&str>) -> String {
        let mut out = String::new();
        for line in &self.spans[rows] {
            out.push_str(&self.text[line.start..line.content_end]);
            if line.end > line.content_end {
                out.push_str(eol.unwrap_or(&self.text[line.content_end..line.end]));
            }
        }
        out
    }
}

/// The edits of `target` that make its lines `into` the lines `from` of
/// `source`, with `eol` as the line break (or the one of `source`).
pub(crate) fn edits<'c>(
    target: &str,
    source: &str,
    eol: Option<&str>,
    changes: impl Iterator<Item = (&'c Range<usize>, &'c Range<usize>)>,
) -> Vec<(Range<usize>, String)> {
    let (target, source) = (Lines::new(target), Lines::new(source));
    let missing = eol.unwrap_or("\n");
    changes
        .map(|(into, from)| {
            let mut text = source.with_breaks(from.clone(), eol);
            // Only the last line of a text may have no break.
            let last_line = into.end == target.spans.len();
            if !text.is_empty() && !last_line && !text.ends_with(['\n', '\r']) {
                text.push_str(missing);
            }
            let unbroken = target.spans.last().is_some_and(|l| l.end == l.content_end);
            if !text.is_empty() && into.start == target.spans.len() && unbroken {
                text.insert_str(0, missing);
            }
            (target.bytes(into), text)
        })
        .collect()
}
