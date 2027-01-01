//! What a save changes in the text: `trim_trailing_whitespace` of
//! `.editorconfig`, and `fixendofline`, which ends the last line with a line
//! break (decision 0112).

use ropey::Rope;

use crate::buffer::Buffer;
use crate::coords::{ByteIdx, CharIdx};
use crate::file_lines::text_end;
use crate::tx::{ChangeSet, Edit, InputEdit, Transaction, TxOrigin};

/// The spaces and tabs before each line break of `text`, and at its end.
fn trailing_blanks(text: &Rope) -> Vec<Edit> {
    let mut edits = Vec::new();
    // Where the blanks that go on until here began.
    let mut blanks = None;
    let mut at = 0;
    let mut cut = |blanks: &mut Option<usize>, end: usize| {
        if let Some(start) = blanks.take() {
            edits.push(Edit::new(ByteIdx(start), ByteIdx(end), ""));
        }
    };
    for byte in text.bytes() {
        match byte {
            b' ' | b'\t' => _ = blanks.get_or_insert(at),
            b'\n' => cut(&mut blanks, at),
            _ => blanks = None,
        }
        at += 1;
    }
    cut(&mut blanks, at);
    edits
}

impl Buffer {
    /// What a save has to change. Nothing in a file that isn't all text, and
    /// nothing while there is something to redo: a redo puts back text that
    /// was never changed.
    ///
    /// The line of `writing_at`, where the user is in the middle of something,
    /// keeps its blanks.
    pub(crate) fn save_edits(&self, writing_at: Option<CharIdx>) -> ChangeSet {
        let is_text = !(self.binary_guard() || self.encoding_lossy() || self.truncated());
        if !is_text || self.can_redo() {
            return ChangeSet::empty();
        }
        let mut edits = Vec::new();
        if self.options().trim_trailing_whitespace {
            edits = trailing_blanks(self.rope());
            if let Some(cursor) = writing_at {
                let line = self.line_bytes(cursor);
                edits.retain(|edit| !line.contains(&edit.start.0));
            }
        }
        if self.options().insert_final_newline {
            self.end_last_line(&mut edits);
        }
        ChangeSet::from_sorted_edits(edits).unwrap_or_else(|_| ChangeSet::empty())
    }

    /// The bytes of the line `at` is in, with its line break.
    fn line_bytes(&self, at: CharIdx) -> std::ops::RangeInclusive<usize> {
        let text = self.rope();
        let line = text.char_to_line(at.0.min(text.len_chars()));
        text.line_to_byte(line)..=text.line_to_byte(line) + text.line(line).len_bytes()
    }

    /// Adds the break that the last line lacks, once `edits` are made.
    fn end_last_line(&self, edits: &mut Vec<Edit>) {
        let text = self.rope();
        let len = self.len_bytes();
        if len == 0 || text_end(text).0 != text.len_chars() {
            return;
        }
        match edits.last_mut().filter(|edit| edit.old_end.0 == len) {
            // The last line had only blanks, and the break before it ends the text.
            Some(edit) if edit.start.0 == 0 || text.byte(edit.start.0 - 1) == b'\n' => {}
            Some(edit) => "\n".clone_into(&mut edit.replacement),
            None => edits.push(Edit::new(ByteIdx(len), ByteIdx(len), "\n")),
        }
    }

    /// Makes `changes`, which [`Self::save_edits`] gave, once they are on disk.
    /// They join the last undo step, so that no undo seems to do nothing.
    pub(crate) fn commit_save_edits(&mut self, changes: ChangeSet) -> Vec<InputEdit> {
        if changes.is_empty() {
            return Vec::new();
        }
        let has_steps = self.can_undo();
        let trims = changes.edits().iter().any(|edit| edit.start < edit.old_end);
        let opened = self.begin_undo_block_at_last_step();
        let tx = Transaction::new(changes, None, None, None, TxOrigin::External);
        let edits = self.commit(tx).unwrap_or_default();
        if opened {
            self.end_undo_block();
        }
        // The user made no edit, so there is nothing to take back but blanks.
        if !has_steps && !trims {
            self.forget_undo();
        }
        edits
    }
}

#[cfg(test)]
#[path = "save_edits_tests.rs"]
mod tests;
