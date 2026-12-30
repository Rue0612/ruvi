//! `R`: typing replaces the characters under the cursor, and `<BS>` brings
//! them back. It is Insert mode with [`Typing::replaced`](crate::insert_keys)
//! set, so `.`, counts and undo work as they do there.

use super::*;
use crate::insert_keys::InsertKey;

/// What one typed character replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Replaced {
    /// How many characters it put in the text.
    added: usize,
    /// The text that was there; empty past the end of the line.
    old: String,
}

impl ModalEngine {
    /// The mode as the statusline names it.
    #[must_use]
    pub const fn mode_label(&self) -> &'static str {
        if matches!(self.mode, Mode::Insert) && self.typing.replaced.is_some() {
            return "REPLACE";
        }
        self.mode.label()
    }

    /// Runs `action` as Replace mode does. `false` when it works as in Insert
    /// mode.
    pub(crate) fn replace_mode_action(
        &mut self,
        action: &Action,
        editor: &mut EditorState,
    ) -> Result<bool, ModalError> {
        if self.typing.replaced.is_none() {
            return Ok(false);
        }
        match action {
            Action::InsertChar(ch) | Action::InsertKey(InsertKey::Literal(ch)) => {
                self.replace_with(*ch, editor)?;
            }
            Action::InsertPaste(text) => {
                self.replace_with_text(&normalize_paste_newlines(text), editor)?;
            }
            Action::InsertKey(InsertKey::Register(name)) => {
                if let Some(entry) = self.read_register(editor, *name) {
                    self.replace_with_text(&normalize_paste_newlines(&entry.text), editor)?;
                }
            }
            Action::Newline => self.replace_newline(editor)?,
            Action::Backspace => {
                self.restore_replaced(editor)?;
            }
            Action::InsertKey(InsertKey::DeleteLine | InsertKey::DeleteWord) => {
                let word_only = *action == Action::InsertKey(InsertKey::DeleteWord);
                self.restore_many(editor, word_only)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn replace_with_text(
        &mut self,
        text: &str,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        for ch in text.chars() {
            if ch == '\n' {
                self.replace_newline(editor)?;
            } else {
                self.replace_with(ch, editor)?;
            }
        }
        Ok(())
    }

    fn replace_with(&mut self, ch: char, editor: &mut EditorState) -> Result<(), ModalError> {
        let (row, col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let line = LineGraphemes::for_line(buf, row);
        let end_col = if col < line_content_char_len(buf, row) {
            line.grapheme_char_end(line.char_col_to_grapheme(col))
        } else {
            col
        };
        let start = buf.rope().line_to_char(row);
        let range = (CharIdx(start + col), CharIdx(start + end_col));
        let old = buf.rope().slice(range.0.0..range.1.0).to_string();
        let text = if ch == '\t' {
            IndentOptions::of(editor).tab_after(&indent::text_before_cursor(editor))
        } else {
            ch.to_string()
        };
        let added = text.chars().count();
        self.pending_autoindent_row = None;
        self.commit_typed(editor, range, &text, CharIdx(range.0.0 + added))?;
        self.remember_replaced(added, old, &text);
        Ok(())
    }

    fn replace_newline(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let before = editor.cursor();
        self.insert_newline(editor)?;
        let added = editor.cursor().0.saturating_sub(before.0);
        self.remember_replaced(added, String::new(), "\n");
        Ok(())
    }

    fn remember_replaced(&mut self, added: usize, old: String, typed: &str) {
        if let Some(replaced) = &mut self.typing.replaced {
            replaced.push(Replaced { added, old });
        }
        if !self.replaying_dot {
            self.active_insert_text.push_str(typed);
        }
    }

    /// Takes the last typed character back, or only moves left when none is
    /// left.
    fn restore_replaced(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let last = self.typing.replaced.as_mut().and_then(Vec::pop);
        let cursor = editor.cursor();
        let Some(Replaced { added, old }) = last else {
            let (row, col) = cursor_row_char_col(editor);
            if col > 0 {
                Self::shift_insert_cursor(editor, false, 1);
            } else if row > 0 {
                let end = line_content_char_len(editor.active_buffer(), row - 1);
                set_cursor_row_char_col(editor, row - 1, end);
            }
            return Ok(());
        };
        let start = CharIdx(cursor.0.saturating_sub(added));
        self.commit_typed(editor, (start, cursor), &old, start)?;
        if !self.replaying_dot {
            self.active_insert_text.pop();
        }
        Ok(())
    }

    /// `<C-w>` and `<C-u>` take back a word, or everything typed.
    fn restore_many(
        &mut self,
        editor: &mut EditorState,
        word_only: bool,
    ) -> Result<(), ModalError> {
        let mut in_word = false;
        while self.typing.replaced.as_ref().is_some_and(|r| !r.is_empty()) {
            let before = indent::text_before_cursor(editor).chars().next_back();
            let blank = before.is_none_or(char::is_whitespace);
            if word_only && in_word && blank {
                return Ok(());
            }
            in_word |= !blank;
            self.restore_replaced(editor)?;
        }
        Ok(())
    }
}
