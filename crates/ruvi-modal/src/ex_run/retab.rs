//! `:retab`: rewrites runs of blanks by the tab width and `expandtab`.

use super::lines::{Rows, commit, replace_lines, text_of};
use super::*;
use crate::indent::{IndentOptions, is_blank, text_before_cursor};

/// `line` with its runs of blanks written again. The columns are the ones of
/// `old`; the blanks follow `new`. A run without a tab changes only when
/// `spaces`, and only if it gets shorter or `expandtab` is on.
fn retabbed(line: &str, old: IndentOptions, new: IndentOptions, spaces: bool) -> String {
    let mut written = String::with_capacity(line.len());
    let (mut column, mut rest) = (0, line);
    while !rest.is_empty() {
        let text = rest.find(is_blank).unwrap_or(rest.len());
        column = old.column_after(column, &rest[..text]);
        written.push_str(&rest[..text]);
        rest = &rest[text..];

        let end = rest.find(|ch| !is_blank(ch)).unwrap_or(rest.len());
        let run = &rest[..end];
        let start = column;
        column = old.column_after(column, run);
        let blanks = new.blanks(start, column);
        let takes = run.contains('\t') || (spaces && blanks.len() < run.len());
        written.push_str(if takes { &blanks } else { run });
        rest = &rest[end..];
    }
    written
}

impl ModalEngine {
    /// Rewrites the blanks of `rows`. `tabstop` is the tab width from now on.
    pub(super) fn retab_rows(
        &mut self,
        rows: Rows,
        spaces: bool,
        tabstop: Option<usize>,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let (row, _) = cursor_row_char_col(editor);
        let old = IndentOptions::of(editor);
        let column = old.column_after(0, &text_before_cursor(editor));
        let want = self.motion_state.curswant.unwrap_or(column);
        let new = IndentOptions {
            tabstop: tabstop.unwrap_or(old.tabstop),
            ..old
        };
        let mut edits = Vec::new();
        for line_row in rows.0..=rows.1 {
            self.ex_run.check_interrupt()?;
            let buf = editor.active_buffer();
            let line = text_of((line_row, line_row), buf);
            let written = retabbed(&line, old, new, spaces);
            if written != line {
                edits.push(replace_lines(&written, (line_row, line_row), buf));
            }
        }
        if !edits.is_empty() {
            commit(edits, editor)?;
        }
        if let Some(value) = tabstop {
            let option = NumberOption::TabStop;
            self.apply_set_option(SetOptionOp::Number { option, value }, editor);
        }
        self.put_cursor(row, want, editor);
        Ok(())
    }
}
