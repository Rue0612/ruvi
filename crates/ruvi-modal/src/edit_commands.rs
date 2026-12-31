//! Normal and Visual commands made of one edit: `<C-a>`, `gp`, `gn` and
//! `]<Space>`.

use super::*;
use crate::numbers::add_to_number;
use crate::text_operators::{commit_edits, line_text};
use ruvi_core::file_lines::text_end;

/// A command that [`Action::Edit`] runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EditCommand {
    /// Add to the number under or after the cursor (`<C-a>`, `<C-x>`).
    AddToNumber {
        /// What to add; negative for `<C-x>`.
        amount: i64,
        /// In Visual mode, add more on each line (`g<C-a>`).
        progressive: bool,
    },
    /// Paste and leave the cursor after the text (`gp`, `gP`).
    PasteAndMove {
        /// Optional register prefix.
        register: Option<RegisterName>,
        /// `true` for `gp`, `false` for `gP`.
        after: bool,
        /// Repeat count.
        count: usize,
    },
    /// Add blank lines around the cursor line (`]<Space>`, `[<Space>`).
    AddBlankLines {
        /// `true` for `[<Space>`.
        above: bool,
        /// How many lines.
        count: usize,
    },
    /// Select the search match at the cursor or the next one (`gn`, `gN`).
    SelectMatch {
        /// `true` for `gn`, `false` for `gN`.
        forward: bool,
    },
}

impl EditCommand {
    /// The command with a count typed before `.`.
    fn with_count(self, count: usize) -> Self {
        match self {
            Self::AddToNumber {
                amount,
                progressive,
            } => Self::AddToNumber {
                amount: signed(count).saturating_mul(amount.signum()),
                progressive,
            },
            Self::PasteAndMove {
                register, after, ..
            } => Self::PasteAndMove {
                register,
                after,
                count,
            },
            Self::AddBlankLines { above, .. } => Self::AddBlankLines { above, count },
            other @ Self::SelectMatch { .. } => other,
        }
    }
}

/// A count as the amount to add to a number.
pub(crate) fn signed(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

impl ModalEngine {
    pub(crate) fn repeat_edit_command(
        &mut self,
        command: EditCommand,
        count: Option<usize>,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let command = match count {
            Some(count) => command.with_count(count.max(1)),
            None => command,
        };
        self.run_edit_command(command, editor)
    }

    pub(crate) fn run_edit_command(
        &mut self,
        command: EditCommand,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let in_visual = self.mode.is_visual();
        match command {
            EditCommand::AddToNumber {
                amount,
                progressive,
            } if in_visual => return self.add_to_selected_numbers(editor, amount, progressive),
            EditCommand::AddToNumber { amount, .. } => add_at_cursor(editor, amount)?,
            EditCommand::PasteAndMove {
                register,
                after,
                count,
            } => self.paste_and_move(editor, register, after, count)?,
            EditCommand::AddBlankLines { above, count } => add_blank_lines(editor, above, count)?,
            EditCommand::SelectMatch { forward } => return self.select_match(editor, forward),
        }
        if !in_visual && !self.replaying_dot {
            self.last_change = Some(RepeatableEdit::Command(command));
        }
        Ok(())
    }

    pub(crate) fn read_register(
        &self,
        editor: &mut EditorState,
        name: RegisterName,
    ) -> Option<RegisterEntry> {
        editor.read_register_with(
            name,
            self.last_search.as_deref(),
            self.last_ex.as_deref(),
            self.last_inserted.as_deref(),
        )
    }

    fn paste_and_move(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        after: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        let name = register.unwrap_or(RegisterName::Unnamed);
        let entry = self.read_register(editor, name);
        self.execute_paste(editor, register, after, count)?;
        let Some(entry) = entry else {
            return Ok(());
        };
        // `execute_paste` ends on the last character it pasted, or at the
        // start of what has more than one line.
        if entry.kind == RegisterKind::Charwise && entry.text.contains('\n') {
            let pasted = entry.text.chars().count() * count;
            editor.set_cursor(CharIdx(editor.cursor().0 + pasted));
            clamp_cursor_to_normal_grapheme(editor);
            return Ok(());
        }
        let (row, col) = cursor_row_char_col(editor);
        let lines = entry.text.lines().count();
        let (row, col) = match entry.kind {
            RegisterKind::Charwise => (row, col + 1),
            RegisterKind::Linewise => (row + lines * count, 0),
            RegisterKind::Blockwise => {
                let width = entry.block_width.unwrap_or(1) * count;
                (row + lines.saturating_sub(1), col + width)
            }
        };
        let last_row = editor.active_buffer().len_lines().saturating_sub(1);
        set_cursor_row_char_col(editor, row.min(last_row), col);
        clamp_cursor_to_normal_grapheme(editor);
        Ok(())
    }

    /// The match that `gn` / `gN` takes: the one at the cursor, or the next.
    pub(crate) fn search_match_range(
        &mut self,
        editor: &EditorState,
        forward: bool,
    ) -> Result<Option<ResolvedRange>, ModalError> {
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let cursor = rope.char_to_byte(editor.cursor().0.min(text_end(rope).0));
        // An active selection grows to the next match, past the one it ends on.
        let grows = usize::from(self.mode.is_visual());
        let matches = self
            .search_engine
            .matches_in(editor.active_buffer_id(), buf)?;
        let matches = matches.iter().filter(|m| m.end_byte > m.start_byte);
        let found = if forward {
            matches
                .clone()
                .find(|m| m.end_byte > cursor + grows)
                .or_else(|| matches.clone().next())
        } else {
            matches
                .clone()
                .rev()
                .find(|m| m.start_byte + grows <= cursor)
                .or_else(|| matches.clone().next_back())
        };
        Ok(found.map(|m| ResolvedRange {
            start: CharIdx(rope.byte_to_char(m.start_byte)),
            end: CharIdx(rope.byte_to_char(m.end_byte)),
            start_row: rope.byte_to_line(m.start_byte),
            end_row: rope.byte_to_line(m.end_byte - 1),
            shape: RangeShape::Charwise,
        }))
    }

    fn select_match(&mut self, editor: &mut EditorState, forward: bool) -> Result<(), ModalError> {
        let Some(range) = self.search_match_range(editor, forward)? else {
            return Ok(());
        };
        let last = CharIdx(range.end.0 - 1);
        let (anchor, cursor) = if forward {
            (range.start, last)
        } else {
            (last, range.start)
        };
        if !self.mode.is_visual() {
            self.mode = Mode::Visual(VisualKind::Char);
            self.visual = Some(VisualState {
                kind: VisualKind::Char,
                anchor,
                block_want_eol: false,
            });
        }
        editor.set_cursor(cursor);
        clamp_cursor_to_normal_grapheme(editor);
        Ok(())
    }
}

fn add_at_cursor(editor: &mut EditorState, amount: i64) -> Result<(), ModalError> {
    let (row, col) = cursor_row_char_col(editor);
    let line = line_text(editor.active_buffer(), row);
    let from: usize = line.chars().take(col).map(char::len_utf8).sum();
    let Some(edit) = add_to_number(&line, from, amount) else {
        return Ok(());
    };
    // The cursor ends on the last digit.
    let chars_before = line[..edit.start].chars().count();
    let new_col = chars_before + edit.new.len() - 1;
    let at = editor.active_buffer().rope().line_to_byte(row);
    let change = Edit::new(ByteIdx(at + edit.start), ByteIdx(at + edit.end), edit.new);
    commit_edits(editor, vec![change])?;
    set_cursor_row_char_col(editor, row, new_col);
    Ok(())
}

fn add_blank_lines(editor: &mut EditorState, above: bool, count: usize) -> Result<(), ModalError> {
    let (row, col) = cursor_row_char_col(editor);
    let buf = editor.active_buffer();
    let line = buf.rope().line_to_char(row);
    let at = if above {
        line
    } else {
        line + line_content_char_len(buf, row)
    };
    let at = ByteIdx(buf.rope().char_to_byte(at));
    commit_edits(editor, vec![Edit::new(at, at, "\n".repeat(count))])?;
    set_cursor_row_char_col(editor, if above { row + count } else { row }, col);
    Ok(())
}
