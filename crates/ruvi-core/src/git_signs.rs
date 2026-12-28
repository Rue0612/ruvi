//! Git signs: which lines of a buffer differ from the Git index, like
//! gitsigns.nvim (`:help git-signs`).
//!
//! `base` reads the indexed text, this module compares it with the buffer,
//! and [`GitSignsWorker`] does both away from the typing thread.

use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::diff::{compute_hunks, diff_line_count};

mod base;
pub(crate) use base::safe_git;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use base::{Base, read as read_base};
mod style;
mod worker;

pub use style::{GitCell, GitSignChars, GitSignStyle};
pub use worker::GitSignsWorker;

#[cfg(test)]
#[path = "git_signs/tests.rs"]
mod tests;

/// How a buffer line differs from the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GitSign {
    /// A new line.
    Add,
    /// A line that replaces an indexed one.
    Change,
    /// Lines were deleted below this one.
    Delete,
    /// Lines were deleted above the first line.
    TopDelete,
    /// A changed line, with more lines deleted than the change added.
    ChangeDelete,
    /// A line of a file Git doesn't track.
    Untracked,
}

/// The signs of one buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitMarks {
    /// The sign of each marked row.
    pub signs: BTreeMap<usize, GitSign>,
    /// The first marked row of each change, in order (`]c` / `[c`).
    pub changes: Vec<usize>,
}

/// The text of `text` with every line break a `\n`, as buffers hold it.
fn with_unix_breaks(text: &str) -> Cow<'_, str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// The marks of a buffer holding `text` whose indexed version is `indexed`.
#[must_use]
pub fn compare(indexed: &str, text: &str) -> GitMarks {
    let mut marks = GitMarks::default();
    for hunk in compute_hunks(&with_unix_breaks(indexed), &with_unix_breaks(text)) {
        if hunk.new_count == 0 {
            let (row, sign) = match hunk.new_start.checked_sub(1) {
                Some(row) => (row, GitSign::Delete),
                None => (0, GitSign::TopDelete),
            };
            marks.signs.insert(row, sign);
            marks.changes.push(row);
            continue;
        }
        marks.changes.push(hunk.new_start);
        for offset in 0..hunk.new_count {
            let sign = if offset >= hunk.old_count {
                GitSign::Add
            } else if offset + 1 == hunk.new_count && hunk.old_count > hunk.new_count {
                GitSign::ChangeDelete
            } else {
                GitSign::Change
            };
            marks.signs.insert(hunk.new_start + offset, sign);
        }
    }
    marks
}

/// The marks of a file Git doesn't track: every line, as one change.
#[must_use]
pub fn untracked(text: &str) -> GitMarks {
    let rows = 0..diff_line_count(&with_unix_breaks(text));
    GitMarks {
        changes: if rows.is_empty() { Vec::new() } else { vec![0] },
        signs: rows.map(|row| (row, GitSign::Untracked)).collect(),
    }
}
