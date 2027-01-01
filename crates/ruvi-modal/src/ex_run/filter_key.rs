//! `!{motion}`, `!!` and `!` on a selection: they write the lines on the
//! command line, where the user types the program for them. What runs is
//! that line, under the rules of any other (decision 0105).

use super::programs::refuse_scratch;
use super::*;
use crate::ex::last_text_row;
use crate::text_operators::operator_cursor;

/// The lines from the cursor's, which is the first of `rows`, as Vim writes
/// them: `.`, `.,.+2`, `.,$`.
fn lines_from_cursor((start, end): (usize, usize), last: usize) -> String {
    if end == start {
        ".".to_owned()
    } else if end == last {
        ".,$".to_owned()
    } else {
        format!(".,.+{}", end - start)
    }
}

impl ModalEngine {
    /// Asks for the program that the lines of `range` go through.
    pub(crate) fn ask_program_for(
        &mut self,
        editor: &mut EditorState,
        target: &OperatorTarget,
        count: usize,
        range: ResolvedRange,
    ) -> Result<(), ModalError> {
        refuse_scratch(editor)?;
        // `!!` leaves the cursor where it is.
        if *target != OperatorTarget::Linewise {
            let (row, col) = operator_cursor(editor, target, count, range);
            set_cursor_row_char_col(editor, row, col);
            clamp_cursor_to_normal_grapheme(editor);
        }
        let last = last_text_row(editor.active_buffer());
        let lines = lines_from_cursor((range.start_row, range.end_row.min(last)), last);
        self.ask_program(&lines, editor)
    }

    /// Asks for the program that the selected lines go through. The selection,
    /// which starts at `start`, was just left.
    pub(crate) fn ask_program_for_selection(
        &mut self,
        editor: &mut EditorState,
        start: CharIdx,
    ) -> Result<(), ModalError> {
        refuse_scratch(editor)?;
        editor.set_cursor(start);
        clamp_cursor_to_normal_grapheme(editor);
        self.ask_program("'<,'>", editor)
    }

    fn ask_program(&mut self, lines: &str, editor: &mut EditorState) -> Result<(), ModalError> {
        self.last_change = Some(RepeatableEdit::Program);
        self.dispatch_action(Action::EnterCommand, editor)?;
        for ch in lines.chars().chain(['!']) {
            self.type_in_cmdline(ch, editor);
        }
        Ok(())
    }
}
