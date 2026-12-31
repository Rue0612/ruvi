//! Taking the text of the file again, as one change that can be undone
//! (decision 0134).

use ropey::Rope;

use super::Buffer;
use crate::coords::{ByteIdx, CharIdx};
use crate::diff::compute_hunks;
use crate::layout::ChangeList;
use crate::tx::{ChangeSet, Edit, InputEdit, Transaction, TxOrigin};
use crate::undo_cursor::same_bytes;

impl Buffer {
    /// Takes the text and the state of `reloaded`, just read from the disk.
    ///
    /// Marks stay on their text, and one undo brings the old text back; the
    /// cursor then goes to `cursor`. Returns the edits, or `None` when the
    /// text was replaced whole: a file that can't be edited has no history.
    pub fn replace_from_disk(
        &mut self,
        reloaded: Self,
        cursor: Option<CharIdx>,
    ) -> Option<Vec<InputEdit>> {
        let edits = if self.is_guarded() || reloaded.is_guarded() {
            self.replace_whole(reloaded.rope.clone());
            None
        } else {
            let changes = line_changes(&self.rope, &reloaded.rope);
            let tx = Transaction::new(changes, cursor, None, None, TxOrigin::External);
            self.commit(tx).ok()
        };
        self.line_ending = reloaded.line_ending;
        self.has_bom = reloaded.has_bom;
        self.encoding_lossy = reloaded.encoding_lossy;
        self.truncated = reloaded.truncated;
        self.large_file_guard = reloaded.large_file_guard;
        self.binary_guard = reloaded.binary_guard;
        self.readonly = reloaded.readonly;
        self.file_identity = reloaded.file_identity;
        self.real_path = reloaded.real_path;
        self.named_by_link = reloaded.named_by_link;
        self.disk_stamp = reloaded.disk_stamp;
        self.reloads += 1;
        self.mark_saved();
        edits
    }

    /// How often the text was read from the disk again.
    #[must_use]
    pub const fn reloads(&self) -> u64 {
        self.reloads
    }

    /// Whether the buffer doesn't hold the file as plain text of a normal size.
    const fn is_guarded(&self) -> bool {
        self.truncated || self.large_file_guard || self.binary_guard || self.encoding_lossy
    }

    fn replace_whole(&mut self, rope: Rope) {
        self.rope = rope;
        self.syntax_journal.mark_reset();
        self.forget_undo();
        self.local_marks.clear();
        self.special_marks.clear();
        self.changelist = ChangeList::new();
        self.version = self.version.next();
        self.change_history.reset(self.version);
        self.inlays.replace(Vec::new());
        if self.breakpoints.clamp(self.len_lines()) {
            self.breakpoints_revision = self.breakpoints_revision.wrapping_add(1);
        }
    }
}

/// The edits that make `new` of `old`, line by line, so that what is not in a
/// changed line stays where it is.
fn line_changes(old: &Rope, new: &Rope) -> ChangeSet {
    let (old, new) = (old.to_string(), new.to_string());
    let (old_at, new_at) = (line_starts(&old), line_starts(&new));
    let mut edits = Vec::new();
    for hunk in compute_hunks(&old, &new) {
        // Line by line as far as both go, and the last one takes the rest.
        let lines = hunk.old_count.min(hunk.new_count).max(1);
        for line in 0..lines {
            let (from, to) = (hunk.old_start + line, hunk.new_start + line);
            let (from_end, to_end) = if line + 1 == lines {
                (
                    hunk.old_start + hunk.old_count,
                    hunk.new_start + hunk.new_count,
                )
            } else {
                (from + 1, to + 1)
            };
            let range = old_at[from]..old_at[from_end];
            let text = &new[new_at[to]..new_at[to_end]];
            edits.push(narrowed(&old[range.clone()], range.start, text));
        }
    }
    ChangeSet::from_sorted_edits(edits).unwrap_or_default()
}

/// The byte each line of `text` starts at, and the end.
fn line_starts(text: &str) -> Vec<usize> {
    let ends = text.split_inclusive('\n').scan(0, |at, line| {
        *at += line.len();
        Some(*at)
    });
    std::iter::once(0).chain(ends).collect()
}

/// `old`, which starts at byte `at`, turned into `new` without touching the
/// text they begin and end with.
fn narrowed(old: &str, at: usize, new: &str) -> Edit {
    let same = same_bytes(old.chars().zip(new.chars()));
    let (old, new, at) = (&old[same..], &new[same..], at + same);
    let same = same_bytes(old.chars().rev().zip(new.chars().rev()));
    let (old, new) = (&old[..old.len() - same], &new[..new.len() - same]);
    Edit::new(ByteIdx(at), ByteIdx(at + old.len()), new)
}

#[cfg(test)]
#[path = "reload_tests.rs"]
mod tests;
