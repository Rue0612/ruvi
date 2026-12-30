//! The Git marks of the open buffers: what the sign column shows and where
//! `]c` / `[c` go.

use std::collections::BTreeMap;

use super::virtual_lines::shown_virtual_lines;
use super::{BufferId, BufferRow, EditorState, WindowId, WindowState, visible_buffer_rows};
use crate::coords::CharIdx;
use crate::file_lines::line_count;
use crate::git_signs::blame::{NOT_COMMITTED, ago};
use crate::git_signs::{GitCell, GitCounts, GitMarks};

/// Whether `win` shows a diff or a review.
pub(super) fn draws_own_changes(win: &WindowState) -> bool {
    win.diff_mode || shown_virtual_lines(win).is_some()
}

impl EditorState {
    /// Replaces the marks of `buffer`. Returns `true` when what they draw changed.
    pub fn set_git_marks(&mut self, buffer: BufferId, marks: GitMarks) -> bool {
        let none = GitMarks::default();
        let same = marks.same_look(self.git_marks.get(&buffer).unwrap_or(&none));
        if marks == none {
            self.git_marks.remove(&buffer);
        } else {
            self.git_marks.insert(buffer, marks);
        }
        !same
    }

    /// The marks of `buffer`.
    #[cfg(test)]
    pub(crate) fn git_marks_of(&self, buffer: BufferId) -> GitMarks {
        self.git_marks.get(&buffer).cloned().unwrap_or_default()
    }

    /// Removes every mark. Returns `true` when there was one.
    pub fn clear_git_marks(&mut self) -> bool {
        let any = !self.git_marks.is_empty();
        self.git_marks.clear();
        any
    }

    /// The marks `win` shows, if any. Diffs and reviews draw their own.
    pub(super) fn shown_git_marks(&self, win: &WindowState) -> Option<&GitMarks> {
        let marks = self.git_marks.get(&win.buffer_id);
        marks.filter(|_| !draws_own_changes(win))
    }

    /// The counts of the file `win` shows.
    pub(super) fn git_counts(&self, win: &WindowState) -> GitCounts {
        let marks = self.git_marks.get(&win.buffer_id);
        marks.map(|marks| marks.counts).unwrap_or_default()
    }

    /// Who last changed the row of the cursor of `win`, when that is asked
    /// for.
    pub(super) fn line_blame(&self, win: &WindowState) -> Option<(BufferRow, String)> {
        let blame = self.shown_git_marks(win)?.blame.as_deref()?;
        let rope = self.buffers.get(&win.buffer_id)?.rope();
        let row = rope.char_to_line(win.cursor.0.min(rope.len_chars()));
        let text = match blame.commit(row) {
            Some(commit) => {
                let age = ago(commit.time);
                format!("{}, {age} - {}", commit.author, commit.summary)
            }
            None => NOT_COMMITTED.to_owned(),
        };
        Some((BufferRow(row), text))
    }

    /// The signs of the rows `win` shows.
    pub(super) fn window_git_signs(
        &self,
        win: &WindowState,
        height: u16,
    ) -> BTreeMap<BufferRow, GitCell> {
        let Some(marks) = self.shown_git_marks(win) else {
            return BTreeMap::new();
        };
        let rows = visible_buffer_rows(win, height);
        marks
            .signs
            .range(rows)
            .map(|(&row, &sign)| {
                let mut cell = win.options.git_style.cell(sign);
                // `signcolumn = "no"` hides the character, not the colors.
                cell.glyph = cell.glyph.filter(|_| win.options.signcolumn);
                (BufferRow(row), cell)
            })
            .collect()
    }

    /// `]c` / `[c`: the next or previous hunk of a diff, else of the changes
    /// against the Git index, wrapping as gitsigns.nvim does. Returns the
    /// message to show.
    pub fn jump_change(&mut self, forward: bool, count: usize) -> Option<String> {
        if self.in_diff_pair(self.active_window) {
            self.jump_diff_hunk(forward, count);
            return None;
        }
        let win = self.windows.get(&self.active_window)?;
        let changes = &self.shown_git_marks(win)?.changes;
        let total = changes.len();
        if total == 0 {
            return None;
        }
        let row = self.cursor_row_byte_col().0.0;
        let first = if forward {
            changes.partition_point(|&start| start <= row) % total
        } else {
            (changes.partition_point(|&start| start < row) + total - 1) % total
        };
        let steps = count.saturating_sub(1) % total;
        let at = if forward {
            (first + steps) % total
        } else {
            (first + total - steps) % total
        };
        let rope = self.active_buffer().rope();
        let target = changes[at].min(line_count(rope).saturating_sub(1));
        let index = CharIdx(rope.line_to_char(target));
        self.set_cursor(index);
        Some(format!("Hunk {} of {total}", at + 1))
    }

    fn in_diff_pair(&self, window: WindowId) -> bool {
        self.active_diff_pair_ids()
            .is_some_and(|(left, right)| window == left || window == right)
    }
}
