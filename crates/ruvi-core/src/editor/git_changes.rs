//! Resetting and previewing the Git changes of the active buffer. Both work
//! on the text of the index the signs were drawn from; neither runs `git`
//! nor writes a file.

use super::diagnostics::FloatMode;
use super::git_signs::draws_own_changes;
use super::{EditorState, FloatInk};
use crate::buffer::LineEnding;
use crate::coords::{ByteIdx, CharIdx};
use crate::file_lines::line_count;
use crate::git_signs::hunks::{Lines, changes, edits, picked};
use crate::git_signs::{GitPick, NO_CHANGE, count_changes};
use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

/// Told when the index has no text to go back to.
const UNTRACKED: &str = "Git doesn't track this file: there is nothing to reset it to";

impl EditorState {
    /// Whether the active window is part of a diff or a review, which have
    /// changes of their own.
    #[must_use]
    pub fn in_diff_or_review(&self) -> bool {
        draws_own_changes(self.active_window())
    }

    /// Puts back the indexed lines of what `pick` chooses, as one change
    /// that `u` undoes. The file is not saved. Returns the message to show.
    pub fn reset_git_changes(&mut self, pick: GitPick) -> String {
        let Some(marks) = self.shown_git_marks(self.active_window()) else {
            return NO_CHANGE.to_owned();
        };
        let Some(indexed) = marks.indexed.clone() else {
            return UNTRACKED.to_owned();
        };
        let buf = self.active_buffer();
        let text = buf.rope().to_string();
        let chosen = picked(&changes(&indexed, &text), pick);
        let Some(first) = chosen.first() else {
            return NO_CHANGE.to_owned();
        };
        let row = first.buffer.start;
        // A buffer keeps `\r` only for a file that mixes line breaks.
        let mixed = buf.line_ending() == LineEnding::Lf && text.contains('\r');
        let eol = (!mixed).then_some("\n");
        let sides = chosen.iter().map(|c| (&c.buffer, &c.indexed));
        let edits = edits(&text, &indexed, eol, sides)
            .into_iter()
            .map(|(range, new)| Edit::new(ByteIdx(range.start), ByteIdx(range.end), new))
            .collect();
        let before = self.cursor();
        let committed = ChangeSet::from_edits(edits, buf.rope()).and_then(|changes| {
            let origin = TxOrigin::User;
            let tx = Transaction::new(changes, Some(before), None, None, origin);
            self.commit_buffer(self.active_buffer_id(), tx)
        });
        if let Err(error) = committed {
            return error.to_string();
        }
        let rope = self.active_buffer().rope();
        let last = line_count(rope).saturating_sub(1);
        let start = CharIdx(rope.line_to_char(row.min(last)));
        if !matches!(pick, GitPick::All) {
            self.set_cursor(start);
        }
        format!("{} reset (u brings it back)", count_changes(chosen.len()))
    }

    /// Shows the change under the cursor in a float: the indexed lines, then
    /// the ones that replace them. Returns the message to show without one.
    pub fn preview_git_change(&mut self) -> Option<String> {
        let row = self.cursor_row_byte_col().0.0;
        let Some(marks) = self.shown_git_marks(self.active_window()) else {
            return Some(NO_CHANGE.to_owned());
        };
        let indexed = marks.indexed.clone().unwrap_or_default();
        let text = self.active_buffer().rope().to_string();
        let all = changes(&indexed, &text);
        let Some(change) = picked(&all, GitPick::Hunk(row)).pop() else {
            return Some(NO_CHANGE.to_owned());
        };
        let at = all.iter().position(|c| *c == change).unwrap_or_default();
        let title = format!("Hunk {} of {}", at + 1, all.len());
        let removed = Lines::new(&indexed)
            .contents(change.indexed)
            .map(|line| (FloatInk::Removed, format!("-{line}")))
            .collect::<Vec<_>>();
        let added = Lines::new(&text)
            .contents(change.buffer)
            .map(|line| (FloatInk::Added, format!("+{line}")))
            .collect::<Vec<_>>();
        self.open_float(title, [removed, added].concat(), None, FloatMode::Normal);
        None
    }
}
