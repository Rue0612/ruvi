//! Where the cursor goes after an undo or a redo: where the change found it,
//! or the first line that changed when that is somewhere else, as in Vim.

use ropey::Rope;

use crate::coords::CharIdx;
use crate::file_lines::{line_count, text_end};
use crate::tx::{ChangeSet, Edit};

/// Rows that one edit takes out and puts in.
struct ChangedRows {
    first: usize,
    /// How many rows are there after the edit.
    after: usize,
}

impl ChangedRows {
    fn of(edit: &Edit, text: &Rope) -> Self {
        let old = text.byte_slice(edit.start.0..edit.old_end.0).to_string();
        let new = edit.replacement.as_str();
        let same = same_bytes(old.chars().zip(new.chars()));
        let (old, new) = (&old[same..], &new[same..]);
        let start = edit.start.0 + same;
        let same = same_bytes(old.chars().rev().zip(new.chars().rev()));
        let (old, new) = (&old[..old.len() - same], &new[..new.len() - same]);
        let end = start + old.len();

        let row = text.byte_to_line(start);
        let after = new.matches('\n').count();
        let ends_line = |byte| {
            text.get_byte(byte)
                .is_none_or(|b| matches!(b, b'\n' | b'\r'))
        };
        let starts_line = |byte| byte == text.line_to_byte(text.byte_to_line(byte));
        let whole_rows_below = ends_line(start)
            && ends_line(end)
            && [old, new]
                .iter()
                .all(|t| t.is_empty() || t.starts_with(['\n', '\r']));
        let whole_rows =
            starts_line(start) && [old, new].iter().all(|t| t.is_empty() || t.ends_with('\n'));
        if whole_rows_below {
            Self {
                first: row + 1,
                after,
            }
        } else if whole_rows {
            Self { first: row, after }
        } else {
            Self {
                first: row,
                after: after + 1,
            }
        }
    }

    /// Whether `row` is one of these, or next to them.
    fn touch(&self, row: usize) -> bool {
        (self.first..=self.first + self.after + 1).contains(&(row + 1))
    }
}

/// Bytes of the pairs of equal characters that come first.
pub(crate) fn same_bytes(pairs: impl Iterator<Item = (char, char)>) -> usize {
    pairs
        .take_while(|(old, new)| old == new)
        .map(|(ch, _)| ch.len_utf8())
        .sum()
}

/// The cursor in `now`, the text after `steps`, each with the text it was
/// applied to. The change found the cursor at `found` of the text `before` it.
pub(crate) fn cursor_after(
    found: CharIdx,
    before: &Rope,
    steps: &[(Rope, ChangeSet)],
    now: &Rope,
) -> CharIdx {
    let found = found.0.min(text_end(before).0);
    let found_row = before.char_to_line(found);
    let found_col = found - before.line_to_char(found_row);

    let edits = steps
        .iter()
        .flat_map(|(text, changes)| changes.edits().iter().rev().map(move |edit| (text, edit)));
    let mut edits = edits.peekable();
    let mut target: Option<usize> = None;
    while let Some((text, edit)) = edits.next() {
        let rows = ChangedRows::of(edit, text);
        if target.is_some_and(|row| row <= rows.first) {
            continue;
        }
        if rows.touch(found_row) {
            target = Some(found_row);
        } else if rows.after > 0 || (target.is_none() && edits.peek().is_none()) {
            target = Some(rows.first);
        }
    }

    let row = target.unwrap_or(found_row).min(line_count(now) - 1);
    let start = now.line_to_char(row);
    let line = now.line(row);
    let col = if row == found_row {
        found_col
    } else {
        line.chars()
            .take_while(|ch| matches!(ch, ' ' | '\t'))
            .count()
    };
    let breaks = line.chars().filter(|ch| matches!(ch, '\n' | '\r')).count();
    CharIdx((start + col.min(line.len_chars() - breaks)).min(text_end(now).0))
}

#[cfg(test)]
#[path = "undo_cursor_tests.rs"]
mod tests;
