//! A multi-line text box: its text, cursor, history of sent entries and how
//! it wraps (decision 0022's docked tab input). Frontend-agnostic: a
//! frontend maps keys to these edits and draws [`TextInput::layout`].

use std::collections::VecDeque;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::visible_text::{visible_grapheme, visible_width};

/// Most earlier entries one input remembers for `<Up>` / `<Down>`.
pub const INPUT_HISTORY_LEN: usize = 100;

/// Drawn for a character that is hidden, as in a password.
const HIDDEN: &str = "•";

/// The text, cursor and history of one text box.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextInput {
    text: String,
    /// Byte offset of the cursor in `text`, on a char boundary.
    cursor: usize,
    /// Sent entries, oldest first.
    history: VecDeque<String>,
    /// Index into `history` while recalling, and the text being typed then.
    recall: Option<(usize, String)>,
}

/// How a [`TextInput`] wraps at a given width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputLayout {
    /// Byte range of `text` on each screen row, top to bottom.
    pub rows: Vec<Range<usize>>,
    /// Cursor as (row, display column within the text area of that row).
    pub cursor: (usize, usize),
}

impl TextInput {
    /// The text typed so far.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Byte offset of the cursor.
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// Inserts `text` at the cursor. Tabs become spaces, `\r\n` and `\r`
    /// become `\n`, other control characters are dropped.
    pub fn insert(&mut self, text: &str) {
        let clean: String = text
            .replace("\r\n", "\n")
            .chars()
            .filter_map(|ch| match ch {
                '\t' => Some(' '),
                '\r' | '\n' => Some('\n'),
                c if c.is_control() => None,
                c => Some(c),
            })
            .collect();
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
        self.recall = None;
    }

    /// Inserts `text` in a box of one line, as far as `max_chars` in all
    /// allow. Line breaks at its end are dropped, the others become spaces.
    pub fn insert_line(&mut self, text: &str, max_chars: usize) {
        let room = max_chars.saturating_sub(self.text.chars().count());
        let one_line = if text.contains(['\n', '\r']) {
            text.trim_end().lines().collect::<Vec<_>>().join(" ")
        } else {
            text.to_owned()
        };
        let fits: String = one_line.chars().take(room).collect();
        self.insert(&fits.replace('\r', " "));
    }

    fn prev_boundary(&self) -> Option<usize> {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
    }

    fn next_boundary(&self) -> Option<usize> {
        let ch = self.text[self.cursor..].chars().next()?;
        Some(self.cursor + ch.len_utf8())
    }

    /// Deletes the character before the cursor.
    pub fn backspace(&mut self) {
        if let Some(start) = self.prev_boundary() {
            self.text.replace_range(start..self.cursor, "");
            self.cursor = start;
        }
    }

    /// Deletes the character under the cursor.
    pub fn delete(&mut self) {
        if let Some(end) = self.next_boundary() {
            self.text.replace_range(self.cursor..end, "");
        }
    }

    /// Deletes the word before the cursor (`<C-w>`).
    pub fn delete_word(&mut self) {
        let before = &self.text[..self.cursor];
        let trimmed = before.trim_end_matches([' ', '\n']);
        let start = trimmed
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
    }

    /// Deletes from the start of the line to the cursor (`<C-u>`).
    pub fn delete_to_line_start(&mut self) {
        let start = self.line_start();
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
    }

    fn line_start(&self) -> usize {
        self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1)
    }

    /// Moves the cursor one character left.
    pub fn left(&mut self) {
        if let Some(i) = self.prev_boundary() {
            self.cursor = i;
        }
    }

    /// Moves the cursor one character right.
    pub fn right(&mut self) {
        if let Some(i) = self.next_boundary() {
            self.cursor = i;
        }
    }

    /// Moves the cursor to the start of its line.
    pub fn home(&mut self) {
        self.cursor = self.line_start();
    }

    /// Moves the cursor to the end of its line.
    pub fn end(&mut self) {
        self.cursor = self.text[self.cursor..]
            .find('\n')
            .map_or(self.text.len(), |i| self.cursor + i);
    }

    /// Takes the text and leaves nothing of it here, not in the history either.
    pub fn take(&mut self) -> String {
        std::mem::take(self).text
    }

    /// Takes the text to send: clears the box and remembers a non-empty
    /// entry for [`Self::older`].
    pub fn submit(&mut self) -> String {
        let text = std::mem::take(&mut self.text);
        self.cursor = 0;
        self.recall = None;
        if !text.trim().is_empty() && self.history.back() != Some(&text) {
            if self.history.len() == INPUT_HISTORY_LEN {
                let _ = self.history.pop_front();
            }
            self.history.push_back(text.clone());
        }
        text
    }

    /// Shows the entry sent before the one shown (`<Up>`).
    pub fn older(&mut self) {
        let index = match &self.recall {
            Some((0, _)) => return,
            Some((i, _)) => i - 1,
            None if self.history.is_empty() => return,
            None => {
                self.recall = Some((self.history.len(), self.text.clone()));
                self.history.len() - 1
            }
        };
        self.show_recalled(index);
    }

    /// Shows the entry sent after the one shown, then the text that was
    /// being typed (`<Down>`).
    pub fn newer(&mut self) {
        let Some((index, _)) = self.recall else {
            return;
        };
        if index + 1 < self.history.len() {
            self.show_recalled(index + 1);
        } else if let Some((_, draft)) = self.recall.take() {
            self.cursor = draft.len();
            self.text = draft;
        }
    }

    fn show_recalled(&mut self, index: usize) {
        let draft = self.recall.take().map(|(_, d)| d).unwrap_or_default();
        self.text = self.history[index].clone();
        self.cursor = self.text.len();
        self.recall = Some((index, draft));
    }

    /// The part around the cursor that fits in `cols` columns of a box of one
    /// line, as the screen shows it, and the cursor's column in it. Only the
    /// first `readable(characters)` characters are shown; the others are dots.
    #[must_use]
    pub fn one_line(&self, cols: usize, readable: impl FnOnce(usize) -> usize) -> (String, usize) {
        let readable = readable(self.text.graphemes(true).count());
        let shown = |(i, g)| {
            if i < readable {
                visible_grapheme(g)
            } else {
                HIDDEN.into()
            }
        };
        let shown: Vec<_> = self.text.graphemes(true).enumerate().map(shown).collect();
        // A cursor inside a cluster shows at the start of it.
        let clusters = self.text.grapheme_indices(true);
        let cursor = clusters
            .take_while(|(i, g)| i + g.len() <= self.cursor)
            .count();
        let (mut first, mut col) = (cursor, 0);
        while let Some(before) = first.checked_sub(1) {
            let width = visible_width(&shown[before]);
            if col + width >= cols {
                break;
            }
            (first, col) = (before, col + width);
        }
        (shown[first..].concat(), col)
    }

    /// Wraps the text into rows of at most `width` display columns. Every
    /// `\n` starts a row; a character that does not fit starts the next.
    /// Invisible characters take the columns of their codes.
    #[must_use]
    pub fn layout(&self, width: usize) -> InputLayout {
        let width = width.max(1);
        let mut rows = Vec::new();
        let (mut start, mut used) = (0, 0);
        let mut cursor = None;
        for (i, grapheme) in self.text.grapheme_indices(true) {
            // A cursor inside a cluster shows at the start of it.
            let here = (i..i + grapheme.len()).contains(&self.cursor);
            if here {
                cursor = Some((rows.len(), used));
            }
            if grapheme == "\n" {
                rows.push(start..i);
                (start, used) = (i + 1, 0);
                continue;
            }
            let w = visible_width(grapheme);
            if used + w > width && used > 0 {
                rows.push(start..i);
                (start, used) = (i, 0);
                if here {
                    cursor = Some((rows.len(), 0));
                }
            }
            used += w;
        }
        // The cursor after the last character may need a row of its own.
        if cursor.is_none() && used >= width {
            rows.push(start..self.text.len());
            (start, used) = (self.text.len(), 0);
        }
        rows.push(start..self.text.len());
        let cursor = cursor.unwrap_or((rows.len() - 1, used));
        InputLayout { rows, cursor }
    }
}

#[cfg(test)]
#[path = "text_input_tests.rs"]
mod tests;
