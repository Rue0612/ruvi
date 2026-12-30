//! Insert mode's control keys, and the `<C-v>` of the command line: deleting words and lines, registers, one
//! Normal command, indent, characters by their code.

use super::*;
use crate::fed_keys::control_char_of;
use crate::motions::{CharClass, char_class};
use crate::normal_once::NormalOnce;
use crate::replace_mode::Replaced;

/// An Insert mode key that [`Action::InsertKey`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InsertKey {
    /// Wait for the key that completes this one.
    Prefix(InsertPrefix),
    /// Insert a register (`<C-r>{reg}`).
    Register(RegisterName),
    /// Insert the text of the last insert again (`<C-a>`).
    LastInserted,
    /// Insert a character as it is, without pairs or indent (`<C-v>`). In the
    /// command line too, where it may be a control character.
    Literal(char),
    /// Delete the word before the cursor (`<C-w>`).
    DeleteWord,
    /// Delete the text before the cursor (`<C-u>`).
    DeleteLine,
    /// Delete the character under the cursor (`<Del>`).
    DeleteForward,
    /// Indent the line one level more or less (`<C-t>`, `<C-d>`).
    Shift {
        /// `true` for `<C-t>`.
        deeper: bool,
    },
    /// Start a new undo step (`<C-g>u`).
    BreakUndo,
    /// Run one Normal command, then go on inserting (`<C-o>`).
    NormalOnce,
    /// Back to Insert mode once the command of `<C-o>` is done.
    Resume,
    /// A key of Select mode, which runs inside an insert.
    Selected(SelectKey),
}

/// A key that waits for more keys in Insert mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InsertPrefix {
    /// `<C-r>`: a register.
    Register,
    /// `<C-v>`: a character, or its code.
    Literal,
    /// `<C-v>` and part of a code.
    Code {
        /// Base of the digits.
        radix: u32,
        /// How many digits can still follow.
        left: u8,
        /// The digits so far.
        value: u32,
    },
    /// `<C-g>`.
    Undo,
    /// `<C-\>`.
    Backslash,
    /// A key of Vim that Ruvi doesn't have, and how many keys belong to it.
    Missing {
        /// The key as typed.
        name: &'static str,
        /// Keys still to take.
        left: u8,
    },
}

/// What Insert mode remembers while it runs.
#[derive(Clone, Debug, Default)]
pub(crate) struct Typing {
    pub prefix: Option<InsertPrefix>,
    /// Where the insert began: `<C-w>` and `<C-u>` stop there once.
    pub start: Option<CharIdx>,
    /// In Replace mode, what each typed character replaced.
    pub replaced: Option<Vec<Replaced>>,
    /// `<C-o>` waits for its command.
    pub normal_once: Option<NormalOnce>,
    /// The insert goes on after `<C-o>`: `.` repeats it only if text follows.
    pub resumed: Option<InsertPos>,
}

impl Typing {
    /// The cursor moved without typing: what comes next is a new insert.
    pub(crate) fn moved(&mut self) {
        self.start = None;
        if let Some(replaced) = &mut self.replaced {
            replaced.clear();
        }
    }
}

/// Built-in Insert keys beyond the plain ones.
pub(crate) fn insert_key(key: KeyPress) -> Option<Action> {
    let plain_or_shift = !key.modifiers.ctrl && !key.modifiers.alt;
    let by_word = !key.modifiers.alt && (key.modifiers.ctrl || key.modifiers.shift);
    let insert = |key| Some(Action::InsertKey(key));
    match key.code {
        KeyCode::Home if plain_or_shift => return Some(Action::LineStart),
        KeyCode::End if plain_or_shift => return Some(Action::LineEnd(1)),
        KeyCode::Delete if plain_or_shift => return insert(InsertKey::DeleteForward),
        KeyCode::PageUp if plain_or_shift => return Some(Action::ScrollPageUp(1)),
        KeyCode::PageDown if plain_or_shift => return Some(Action::ScrollPageDown(1)),
        KeyCode::Left if by_word => return Some(motion(MotionKind::WordBack)),
        KeyCode::Right if by_word => return Some(motion(MotionKind::WordForward)),
        _ => {}
    }
    let KeyCode::Char(ch) = key.code else {
        return None;
    };
    if key.modifiers != KeyModifiers::CTRL {
        return None;
    }
    match ch {
        'c' => Some(Action::ExitInsert),
        'h' => Some(Action::Backspace),
        'j' | 'm' => Some(Action::Newline),
        'i' => Some(Action::InsertChar('\t')),
        'w' => insert(InsertKey::DeleteWord),
        'u' => insert(InsertKey::DeleteLine),
        't' => insert(InsertKey::Shift { deeper: true }),
        'd' => insert(InsertKey::Shift { deeper: false }),
        'a' => insert(InsertKey::LastInserted),
        'o' => insert(InsertKey::NormalOnce),
        'r' => insert(InsertKey::Prefix(InsertPrefix::Register)),
        'v' | 'q' => insert(InsertKey::Prefix(InsertPrefix::Literal)),
        'g' => insert(InsertKey::Prefix(InsertPrefix::Undo)),
        '\\' => insert(InsertKey::Prefix(InsertPrefix::Backslash)),
        'x' => insert(InsertKey::Prefix(InsertPrefix::Missing {
            name: "<C-x>",
            left: 1,
        })),
        'k' => insert(InsertKey::Prefix(InsertPrefix::Missing {
            name: "<C-k>",
            left: 2,
        })),
        _ => None,
    }
}

const fn motion(kind: MotionKind) -> Action {
    Action::Motion { kind, count: 1 }
}

/// How `<C-v>{ch}` starts a code: its base, its digits and the first of them.
fn code_start(ch: char) -> Option<InsertPrefix> {
    let (radix, left, value) = match ch {
        'u' => (16, 4, 0),
        'U' => (16, 8, 0),
        'x' | 'X' => (16, 2, 0),
        'o' | 'O' => (8, 3, 0),
        _ => (10, 2, ch.to_digit(10)?),
    };
    Some(InsertPrefix::Code { radix, left, value })
}

impl ModalEngine {
    /// The key after an [`InsertPrefix`]. It never types itself, unless it is
    /// what `<C-v>` waits for or ends its code.
    pub(crate) fn complete_insert_prefix(
        &mut self,
        prefix: InsertPrefix,
        key: KeyPress,
        ctx: &ScopeContext,
    ) -> Vec<Action> {
        let ch = match key.code {
            KeyCode::Char(ch) => Some(ch),
            _ => None,
        };
        let is_plain = !key.modifiers.ctrl && !key.modifiers.alt;
        let insert = |key| vec![Action::InsertKey(key)];
        match prefix {
            InsertPrefix::Code { radix, left, value } => {
                return self.complete_code(radix, left, value, key, ctx);
            }
            InsertPrefix::Literal if self.mode == Mode::Command => {
                return self.complete_literal(key, is_plain);
            }
            _ if key == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE) => {}
            InsertPrefix::Register if is_plain => match ch.and_then(RegisterName::parse) {
                Some(name) => return insert(InsertKey::Register(name)),
                None => self.say_unknown("<C-r>", key),
            },
            // `<C-r><C-r>` and `<C-r><C-o>` take the register that follows.
            InsertPrefix::Register if matches!(ch, Some('r' | 'o' | 'p')) => {
                self.typing.prefix = Some(prefix);
            }
            InsertPrefix::Register => self.say_unknown("<C-r>", key),
            InsertPrefix::Literal => return self.complete_literal(key, is_plain),
            InsertPrefix::Undo => match ch {
                Some('u') => return insert(InsertKey::BreakUndo),
                Some('j') => return vec![Action::MoveDown(1)],
                Some('k') => return vec![Action::MoveUp(1)],
                _ => self.say_unknown("<C-g>", key),
            },
            InsertPrefix::Backslash => match ch {
                Some('n') if !is_plain => return vec![Action::ExitInsert],
                Some('o') if !is_plain => return insert(InsertKey::NormalOnce),
                _ => self.say_unknown("<C-\\>", key),
            },
            InsertPrefix::Missing { name, left } if left > 1 => {
                let left = left - 1;
                self.typing.prefix = Some(InsertPrefix::Missing { name, left });
            }
            InsertPrefix::Missing { name, .. } => {
                self.status_message
                    .show(format!("Ruvi doesn't have {name} yet"));
            }
        }
        Vec::new()
    }

    fn say_unknown(&mut self, typed: &str, key: KeyPress) {
        self.status_message
            .show(format!("No command for {typed}{}", key.to_notation()));
    }

    fn complete_literal(&mut self, key: KeyPress, is_plain: bool) -> Vec<Action> {
        let ch = match key.code {
            KeyCode::Tab => '\t',
            KeyCode::Char(ch) if is_plain => {
                if let Some(code) = code_start(ch) {
                    self.typing.prefix = Some(code);
                    return Vec::new();
                }
                ch
            }
            _ => {
                let control = control_char_of(key).filter(|_| self.mode == Mode::Command);
                let Some(ch) = control else {
                    self.say_unknown("<C-v>", key);
                    return Vec::new();
                };
                ch
            }
        };
        vec![Action::InsertKey(InsertKey::Literal(ch))]
    }

    fn complete_code(
        &mut self,
        radix: u32,
        left: u8,
        value: u32,
        key: KeyPress,
        ctx: &ScopeContext,
    ) -> Vec<Action> {
        let digit = match key.code {
            KeyCode::Char(ch) if key.modifiers.is_empty() => ch.to_digit(radix),
            _ => None,
        };
        let value = digit.map_or(value, |digit| {
            value.saturating_mul(radix).saturating_add(digit)
        });
        if digit.is_some() && left > 1 {
            let left = left - 1;
            self.typing.prefix = Some(InsertPrefix::Code { radix, left, value });
            return Vec::new();
        }
        let mut actions = Vec::new();
        let in_command = self.mode == Mode::Command;
        let not_typed = if in_command { '\n' } else { '\r' };
        match char::from_u32(value).filter(|&ch| ch != '\0' && ch != not_typed) {
            Some('\n') => actions.push(Action::Newline),
            Some(ch) => actions.push(Action::InsertKey(InsertKey::Literal(ch))),
            None => self
                .status_message
                .show(format!("{value} is not the code of a character")),
        }
        if digit.is_none() {
            // The key only ended the code, so it still does its own work.
            actions.extend(if in_command {
                self.command_mode_key(key, ctx)
            } else {
                self.insert_mode_key(key, ctx)
            });
        }
        actions
    }

    pub(crate) fn run_insert_key(
        &mut self,
        key: InsertKey,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        match key {
            InsertKey::Prefix(prefix) => self.typing.prefix = Some(prefix),
            InsertKey::Register(name) => {
                if let Some(entry) = self.read_register(editor, name) {
                    self.type_text(&normalize_paste_newlines(&entry.text), editor)?;
                }
            }
            InsertKey::LastInserted => {
                if let Some(text) = self.last_inserted.clone() {
                    self.type_text(&text, editor)?;
                }
            }
            InsertKey::Literal(ch) if self.mode == Mode::Command => {
                self.type_in_cmdline(ch, editor);
            }
            InsertKey::Literal(ch) => self.type_text(ch.encode_utf8(&mut [0; 4]), editor)?,
            InsertKey::DeleteWord => self.delete_before_cursor(editor, chars_of_word)?,
            InsertKey::DeleteLine => self.delete_before_cursor(editor, chars_of_line)?,
            InsertKey::DeleteForward => self.delete_forward(editor)?,
            InsertKey::Shift { deeper } => self.shift_while_typing(editor, deeper)?,
            InsertKey::BreakUndo => self.break_insert_undo(editor),
            InsertKey::NormalOnce => self.start_normal_once(editor)?,
            InsertKey::Resume => self.resume_insert(editor)?,
            InsertKey::Selected(key) => self.run_select_key(key, editor)?,
        }
        Ok(())
    }

    fn type_text(&mut self, text: &str, editor: &mut EditorState) -> Result<(), ModalError> {
        if text.is_empty() {
            return Ok(());
        }
        self.insert_text(text, editor)?;
        if !self.replaying_dot {
            self.active_insert_text.push_str(text);
        }
        Ok(())
    }

    /// Before each Insert mode action. `true` when Replace mode did it already.
    pub(crate) fn before_insert_action(
        &mut self,
        action: &Action,
        editor: &mut EditorState,
    ) -> Result<bool, ModalError> {
        self.note_typing(action, editor);
        self.replace_mode_action(action, editor)
    }

    /// Remembers where the insert began.
    fn note_typing(&mut self, action: &Action, editor: &EditorState) {
        let cursor = editor.cursor();
        let start = self.typing.start.map_or(cursor, |start| start.min(cursor));
        self.typing.start = Some(start);
        if *action != Action::ExitInsert
            && let Some(pos) = self.typing.resumed.take()
        {
            self.active_insert_kind = Some(ActiveInsertKind::Normal { pos, count: 1 });
        }
    }

    /// `<C-w>` and `<C-u>`: deletes the characters before the cursor that
    /// `chars_to_delete` counts, up to where the insert began. The deletion is
    /// its own undo step, as in Neovim.
    fn delete_before_cursor(
        &mut self,
        editor: &mut EditorState,
        chars_to_delete: fn(&[char]) -> usize,
    ) -> Result<(), ModalError> {
        self.break_insert_undo(editor);
        let (row, col) = cursor_row_char_col(editor);
        let typed = if col == 0 {
            self.insert_backspace(editor)?;
            1
        } else {
            let line = editor.active_buffer().rope().line_to_char(row);
            let before: Vec<char> = indent::text_before_cursor(editor).chars().collect();
            let from_start = self
                .typing
                .start
                .and_then(|start| (line + col).checked_sub(start.0))
                .filter(|&typed| typed > 0)
                .unwrap_or(col);
            let count = chars_to_delete(&before).min(from_start);
            self.replace_before_cursor(count, "", editor)?;
            if count == col {
                self.pending_autoindent_row = None;
            }
            count
        };
        if !self.replaying_dot {
            for _ in 0..typed {
                self.active_insert_text.pop();
            }
        }
        Ok(())
    }

    fn delete_forward(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let (row, col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let line = buf.rope().line_to_char(row);
        let graphemes = LineGraphemes::for_line(buf, row);
        let end = if col < line_content_char_len(buf, row) {
            line + graphemes.grapheme_char_end(graphemes.char_col_to_grapheme(col))
        } else if row + 1 < buf.len_lines() {
            buf.rope().line_to_char(row + 1)
        } else {
            return Ok(());
        };
        let cursor = editor.cursor();
        self.commit_typed(editor, (cursor, CharIdx(end)), "", cursor)
    }

    /// `<C-t>` / `<C-d>`: the indent goes to the next multiple of `shiftwidth`.
    fn shift_while_typing(
        &mut self,
        editor: &mut EditorState,
        deeper: bool,
    ) -> Result<(), ModalError> {
        let (row, col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let old = leading_indent_string(buf, row);
        let new = IndentOptions::of(editor).rounded(&old, deeper);
        let start = buf.rope().line_to_char(row);
        let old_len = old.chars().count();
        let col = (col + new.chars().count()).saturating_sub(old_len);
        let range = (CharIdx(start), CharIdx(start + old_len));
        self.commit_typed(editor, range, &new, CharIdx(start + col))?;
        self.typing.start = None;
        Ok(())
    }

    /// Replaces `range` as part of the insert, with the cursor at `cursor`.
    pub(crate) fn commit_typed(
        &mut self,
        editor: &mut EditorState,
        range: (CharIdx, CharIdx),
        text: &str,
        cursor: CharIdx,
    ) -> Result<(), ModalError> {
        let group = self.ensure_insert_undo_group(editor);
        let rope = editor.active_buffer().rope();
        let start = ByteIdx(rope.char_to_byte(range.0.0));
        let end = ByteIdx(rope.char_to_byte(range.1.0));
        let changes = ChangeSet::single(Edit::new(start, end, text), rope)?;
        let tx = Transaction::new(
            changes,
            Some(editor.cursor()),
            Some(cursor),
            Some(group),
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.motion_state.curswant = None;
        Ok(())
    }
}

/// The mark that `gi` goes to.
pub(crate) const LAST_INSERT_MARK: char = '^';

pub(crate) fn mark_last_insert(editor: &mut EditorState) {
    let (row, byte_col) = editor.cursor_row_byte_col();
    if let Some(buf) = editor.buffer_mut(editor.active_buffer_id()) {
        let point = ruvi_core::coords::BufferPoint::new(row, byte_col);
        buf.set_mark(LAST_INSERT_MARK, point);
    }
}

/// `<C-w>`: blanks, then the characters of one kind before them.
fn chars_of_word(before: &[char]) -> usize {
    let blanks = before.iter().rev().take_while(|ch| ch.is_whitespace());
    let blanks = blanks.count();
    let word = &before[..before.len() - blanks];
    let Some(kind) = word.last().map(|&ch| char_class(ch)) else {
        return blanks;
    };
    debug_assert!(kind != CharClass::Whitespace, "the blanks were skipped");
    let same = word.iter().rev().take_while(|&&ch| char_class(ch) == kind);
    blanks + same.count()
}

/// `<C-u>`: the line up to its first character, or the indent itself.
fn chars_of_line(before: &[char]) -> usize {
    let indent = before.iter().take_while(|ch| ch.is_whitespace()).count();
    if indent < before.len() {
        before.len() - indent
    } else {
        before.len()
    }
}
