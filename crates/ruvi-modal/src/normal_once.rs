//! `<C-o>` in Insert mode: one Normal command, then the insert goes on.

use super::*;

/// Where the cursor was when `<C-o>` was typed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NormalOnce {
    row: usize,
    /// Characters before it on its line.
    col: usize,
    at_line_end: bool,
    pos: InsertPos,
}

impl ModalEngine {
    /// `<C-o>`: ends the insert, but keeps the cursor where it is.
    pub(crate) fn start_normal_once(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        if !self.replaying_dot {
            // `.` repeats what was typed, not the `<C-o>`.
            self.active_insert_keys.pop();
        }
        let pos = if self.typing.replaced.is_some() {
            InsertPos::Replace
        } else {
            InsertPos::Before
        };
        let had_text_before = cursor_row_char_col(editor).1 > 0;
        self.pending_autoindent_row = None;
        self.exit_insert(editor)?;
        let (row, col) = cursor_row_char_col(editor);
        let mut at_line_end = false;
        if had_text_before {
            let line = LineGraphemes::for_line(editor.active_buffer(), row);
            let next = line.char_col_to_grapheme(col) + 1;
            at_line_end = next >= line.len();
            if !at_line_end {
                set_cursor_row_char_col(editor, row, line.grapheme_to_char_col(next, false));
            }
        }
        self.typing.normal_once = Some(NormalOnce {
            row,
            col: cursor_row_char_col(editor).1,
            at_line_end,
            pos,
        });
        Ok(())
    }

    /// Follows every key typed after `<C-o>`: once its command is done, the
    /// insert goes on.
    pub(crate) fn resume_insert(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        if self.mode == Mode::Insert {
            // The command was an insert of its own (`<C-o>A`).
            self.typing.normal_once = None;
            return Ok(());
        }
        if self.mode != Mode::Normal || self.waits_for_key() || self.has_pending_confirm() {
            return Ok(());
        }
        let Some(once) = self.typing.normal_once.take() else {
            return Ok(());
        };
        let (row, col) = cursor_row_char_col(editor);
        // `$` wants a column past the line, so it goes on after the last character.
        let wants_end = self
            .motion_state
            .curswant
            .is_some_and(|want| want > current_display_col(editor));
        let line = LineGraphemes::for_line(editor.active_buffer(), row);
        let on_last = line.char_col_to_grapheme(col) + 1 >= line.len();
        // A command that deleted the rest of the line (`D`) leaves its end there.
        let rest_deleted = line.total_chars > 0 && line.total_chars == once.col;
        let same_place = once.row == row && (once.at_line_end || rest_deleted);
        let after_last = on_last && (wants_end || same_place);
        // Entering Insert mode clears the message, which can be the command's.
        let message = std::mem::take(&mut self.status_message);
        self.enter_insert(once.pos, editor)?;
        self.status_message = message;
        if after_last {
            let end = line.grapheme_to_char_col(line.len(), true);
            set_cursor_row_char_col(editor, row, end);
        }
        self.typing.resumed = Some(once.pos);
        self.active_insert_kind = None;
        self.active_insert_keys.clear();
        self.active_insert_text.clear();
        Ok(())
    }
}
