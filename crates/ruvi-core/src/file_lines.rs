//! Which lines a file has (decision 0110): a line break ends its line, it does
//! not start another. The text keeps every byte of the file; only what counts
//! as a line is decided here.

use ropey::Rope;

use crate::coords::{ByteIdx, CharIdx};
use crate::tx::ChangeSet;

/// Characters in the break that ends the last line: 0 without one.
fn last_break_chars(text: &Rope) -> usize {
    let end = text.len_chars();
    match text.get_char(end.wrapping_sub(1)) {
        Some('\n') if end > 1 && text.char(end - 2) == '\r' => 2,
        Some('\n' | '\r') => 1,
        _ => 0,
    }
}

/// How many lines `text` has. An empty text has one, which is empty.
#[must_use]
pub fn line_count(text: &Rope) -> usize {
    text.len_lines() - usize::from(last_break_chars(text) > 0)
}

/// The end of the last line, before the break that ends it. The cursor never
/// goes past it.
#[must_use]
pub fn text_end(text: &Rope) -> CharIdx {
    CharIdx(text.len_chars() - last_break_chars(text))
}

/// [`text_end`] in bytes.
#[must_use]
pub fn text_end_byte(text: &Rope) -> ByteIdx {
    // A line break is ASCII: one byte for each character.
    ByteIdx(text.len_bytes() - last_break_chars(text))
}

impl ChangeSet {
    /// The last character `text` gets, if these edits change its end and leave
    /// something in it.
    fn new_last_char(&self, text: &Rope) -> Option<char> {
        let mut end = text.len_bytes();
        for edit in self.edits().iter().rev() {
            if edit.old_end.0 < end {
                break;
            }
            if let Some(last) = edit.replacement.chars().next_back() {
                return Some(last);
            }
            end = edit.start.0;
        }
        let before = text.byte_to_char(end).checked_sub(1)?;
        (end < text.len_bytes()).then(|| text.char(before))
    }

    /// The same change to the lines of `text`, for someone who edits lines
    /// and not bytes: a last break that the edits take or leave behind would
    /// add or hide a line, so the text gets one more.
    #[must_use]
    pub fn keeping_lines(self, text: &Rope) -> Self {
        let Some(last) = self.new_last_char(text) else {
            return self;
        };
        let had_break = last_break_chars(text) > 0;
        let has_break = matches!(last, '\n' | '\r');
        if had_break == has_break {
            return self;
        }
        let mut edits = self.edits().to_vec();
        if let Some(edit) = edits.last_mut() {
            edit.replacement.push('\n');
        }
        Self::from_sorted_edits(edits).unwrap_or(self)
    }
}

#[cfg(test)]
#[path = "file_lines_tests.rs"]
mod tests;
