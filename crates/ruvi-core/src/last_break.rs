//! `fixendofline`: a save ends the last line with a line break (decision 0112).

use crate::buffer::Buffer;
use crate::coords::ByteIdx;
use crate::file_lines::text_end;
use crate::tx::{ChangeSet, Edit, InputEdit, Transaction, TxOrigin};

impl Buffer {
    /// Whether a save has to add the break of the last line. Not to a file
    /// that isn't all text, and not while there is something to redo: a redo
    /// puts back text that never had the break.
    pub(crate) fn lacks_last_break(&self) -> bool {
        let text = self.rope();
        let is_text = !(self.binary_guard() || self.encoding_lossy() || self.truncated());
        self.options().insert_final_newline
            && is_text
            && !self.can_redo()
            && text.len_chars() > 0
            && text_end(text).0 == text.len_chars()
    }

    /// Adds the break that [`Self::lacks_last_break`] tells of, once it is on
    /// disk. It joins the last undo step, so that no undo seems to do nothing.
    pub(crate) fn add_last_break(&mut self) -> Vec<InputEdit> {
        if !self.lacks_last_break() {
            return Vec::new();
        }
        let end = ByteIdx(self.len_bytes());
        let edit = Edit::new(end, end, "\n");
        let Ok(changes) = ChangeSet::single(edit, self.rope()) else {
            return Vec::new();
        };
        let has_steps = self.can_undo();
        let opened = self.begin_undo_block_at_last_step();
        let tx = Transaction::new(changes, None, None, None, TxOrigin::External);
        let edits = self.commit(tx).unwrap_or_default();
        if opened {
            self.end_undo_block();
        }
        if !has_steps {
            self.forget_undo();
        }
        edits
    }
}

#[cfg(test)]
#[path = "last_break_tests.rs"]
mod tests;
