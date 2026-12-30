//! Select mode: the text of a snippet's field is selected, and what is typed
//! takes its place.
//!
//! It runs inside an insert, so a key that types goes back to Insert mode.
//! As in Neovim, the arrows change the selection, `<C-g>` makes it a Visual
//! one and `<Esc>` ends in Normal mode. Unlike Neovim, the text that is typed
//! over goes to no register, and `<BS>` stays in Insert mode, ready to type.

use std::ops::Range;

use super::*;
use crate::indent::IndentOptions;

/// A key of Select mode, as [`InsertKey::Selected`] runs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectKey {
    /// Type this character in place of the selection.
    Type(char),
    /// Break the line in place of the selection (`<CR>`).
    Newline,
    /// Delete the selection and go on in Insert mode (`<BS>`, `<Del>`).
    Delete,
    /// Go on with the same selection in Visual mode (`<C-g>`).
    ToVisual,
}

/// The built-in keys of Select mode.
pub(crate) fn select_single_key(key: KeyPress) -> Option<Action> {
    let selected = |key| Some(Action::InsertKey(InsertKey::Selected(key)));
    let plain = key.modifiers.is_empty();
    match key.code {
        KeyCode::Esc => Some(Action::ExitInsert),
        KeyCode::Char('[' | 'c') if key.modifiers == KeyModifiers::CTRL => Some(Action::ExitInsert),
        KeyCode::Char('g') if key.modifiers == KeyModifiers::CTRL => selected(SelectKey::ToVisual),
        KeyCode::Char('h') if key.modifiers == KeyModifiers::CTRL => selected(SelectKey::Delete),
        KeyCode::Backspace | KeyCode::Delete if plain => selected(SelectKey::Delete),
        KeyCode::Enter if plain => selected(SelectKey::Newline),
        KeyCode::Tab if plain => selected(SelectKey::Type('\t')),
        KeyCode::Left if plain => Some(Action::MoveLeft(1)),
        KeyCode::Right if plain => Some(Action::MoveRight(1)),
        KeyCode::Up if plain => Some(Action::MoveUp(1)),
        KeyCode::Down if plain => Some(Action::MoveDown(1)),
        KeyCode::Home if plain => Some(Action::LineStart),
        KeyCode::End if plain => Some(Action::LineEnd(1)),
        KeyCode::Char(ch) if !key.modifiers.ctrl && !key.modifiers.alt && !ch.is_control() => {
            selected(SelectKey::Type(ch))
        }
        _ => None,
    }
}

/// One level of the active buffer's indent.
#[must_use]
pub fn indent_step(editor: &EditorState) -> String {
    IndentOptions::of(editor).shifted("", 1, true)
}

impl ModalEngine {
    /// Takes an insert to `field`, a place of a snippet: its text is selected
    /// in Select mode, and with no text Insert mode goes on there. What is
    /// typed next is an insert of its own, for undo and for `.`. Does nothing
    /// outside an insert.
    pub fn go_to_field(&mut self, editor: &mut EditorState, field: Range<CharIdx>) {
        if !matches!(self.mode, Mode::Insert | Mode::Select) {
            return;
        }
        self.unselect(editor);
        self.pending_autoindent_row = None;
        self.typing.moved();
        self.active_insert_kind = Some(ActiveInsertKind::Normal {
            pos: InsertPos::Before,
            count: 1,
        });
        self.active_insert_keys.clear();
        self.active_insert_text.clear();
        self.break_insert_undo(editor);
        if field.is_empty() {
            editor.set_cursor(field.start);
            return;
        }
        editor.set_cursor(last_char(editor.active_buffer(), field.end));
        self.mode = Mode::Select;
        self.visual = Some(VisualState {
            kind: VisualKind::Char,
            anchor: field.start,
            block_want_eol: false,
        });
    }

    /// Leaves Select mode for Insert mode, with the cursor after the
    /// selection. Does nothing in another mode.
    pub(crate) fn unselect(&mut self, editor: &mut EditorState) {
        if self.mode != Mode::Select {
            return;
        }
        self.mode = Mode::Insert;
        if self.visual.take().is_some() {
            let after = after_char(editor.active_buffer(), editor.cursor());
            editor.set_cursor(after);
        }
    }

    pub(crate) fn run_select_key(
        &mut self,
        key: SelectKey,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let Some(selection) = self.visual.filter(|_| self.mode == Mode::Select) else {
            return Ok(());
        };
        let cursor = editor.cursor();
        if key == SelectKey::ToVisual {
            self.exit_insert(editor)?;
            editor.set_cursor(cursor);
            self.mode = Mode::Visual(selection.kind);
            self.visual = Some(selection);
            return Ok(());
        }
        let start = selection.anchor.min(cursor);
        let end = after_char(editor.active_buffer(), selection.anchor.max(cursor));
        self.visual = None;
        self.mode = Mode::Insert;
        self.commit_typed(editor, (start, end), "", start)?;
        let (action, key) = match key {
            SelectKey::Type(ch) => (Action::InsertChar(ch), KeyCode::Char(ch)),
            SelectKey::Newline => (Action::Newline, KeyCode::Enter),
            SelectKey::Delete | SelectKey::ToVisual => return Ok(()),
        };
        if !self.replaying_dot {
            // `.` types the field's new text again.
            let key = KeyPress::new(key, KeyModifiers::NONE).normalized();
            self.active_insert_keys.push(key);
        }
        self.dispatch_action(action, editor)?;
        Ok(())
    }
}

/// The start of the character that ends at `end`.
fn last_char(buffer: &Buffer, end: CharIdx) -> CharIdx {
    let rope = buffer.rope();
    let before = end.0.saturating_sub(1);
    let row = rope.char_to_line(before);
    let line = rope.line_to_char(row);
    let col = before - line;
    if col >= line_content_char_len(buffer, row) {
        return CharIdx(before);
    }
    let graphemes = LineGraphemes::for_line(buffer, row);
    let start = graphemes.grapheme_to_char_col(graphemes.char_col_to_grapheme(col), true);
    CharIdx(line + start)
}

/// Where the character at `at` ends, its line break included.
fn after_char(buffer: &Buffer, at: CharIdx) -> CharIdx {
    let at = at.0.min(buffer.text_end().0);
    let row = buffer.rope().char_to_line(at);
    let line = buffer.rope().line_to_char(row);
    let end = if at - line < line_content_char_len(buffer, row) {
        let graphemes = LineGraphemes::for_line(buffer, row);
        line + graphemes.grapheme_char_end(graphemes.char_col_to_grapheme(at - line))
    } else if row + 1 < buffer.len_lines() {
        buffer.rope().line_to_char(row + 1)
    } else {
        at
    };
    CharIdx(end)
}

#[cfg(test)]
#[path = "select_mode_tests.rs"]
mod tests;
