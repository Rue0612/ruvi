//! Indentation by the syntax tree: where a new line starts, and the keys that
//! move a line when typed, as Neovim's `indentexpr` and `indentkeys` do.

use std::cmp::Ordering;

use ruvi_core::editor::IndentWidths;

use super::IndentOptions;
use crate::*;

/// A typed key that asks for the line to be indented again.
#[derive(Clone, Copy)]
enum Trigger {
    /// One of these as the first character of the line.
    First(&'static str),
    /// One of these anywhere.
    Any(&'static str),
    /// One of these words, completed at the start of the line.
    Words(&'static [&'static str]),
}

use Trigger::{Any, First, Words};

const BRACES: &str = "{})]#";

/// Neovim's `indentkeys` of each filetype, as its bundled ftplugins set them.
fn triggers(filetype: &str) -> &'static [Trigger] {
    match filetype {
        "rust" => &[First("{}[]()")],
        "json" => &[First("{})[]")],
        "python" => &[First("{})]"), Any(":"), Words(&["elif", "except", "else"])],
        "lua" => &[First(BRACES), Words(&["else", "end", "until"])],
        "yaml" => &[First("}]-"), Any(":")],
        "css" => &[First("{}")],
        "html" => &[Any("<>{}")],
        "go" => &[First(BRACES), Any(":"), Words(&["else"])],
        _ => &[First(BRACES), Words(&["else"])],
    }
}

/// Whether typing the last character of `before`, the line up to the cursor,
/// asks for a new indent.
fn triggered(filetype: &str, before: &str) -> bool {
    let typed = before.trim_start_matches([' ', '\t']);
    let Some(last) = typed.chars().last() else {
        return false;
    };
    triggers(filetype).iter().any(|trigger| match *trigger {
        First(keys) => typed.len() == last.len_utf8() && keys.contains(last),
        Any(keys) => keys.contains(last),
        Words(words) => words.contains(&typed),
    })
}

impl ModalEngine {
    /// Gives `row` the indent its syntax asks for, keeping the cursor on the
    /// same text. Returns `false` when the syntax has nothing to say, which
    /// leaves the line as it is.
    pub(crate) fn indent_by_syntax(
        &mut self,
        row: usize,
        editor: &mut EditorState,
    ) -> Result<bool, ModalError> {
        let options = IndentOptions::of(editor);
        let widths = IndentWidths {
            shiftwidth: options.shiftwidth,
            tabstop: options.tabstop,
        };
        let Some(columns) = editor.syntax_indent(row, widths) else {
            return Ok(false);
        };
        let buf = editor.active_buffer();
        let old = leading_indent_string(buf, row);
        let new = options.blanks(0, columns);
        if old == new {
            return Ok(true);
        }
        let rope = buf.rope();
        let line_start = rope.line_to_char(row);
        let start = rope.char_to_byte(line_start);
        let cursor = editor.cursor();
        let (cursor_row, cursor_col) = cursor_row_char_col(editor);
        let changes = ChangeSet::single(
            Edit::new(ByteIdx(start), ByteIdx(start + old.len()), new.as_str()),
            rope,
        )?;
        // Indents are spaces and tabs, so bytes count characters.
        let moved = match cursor_row.cmp(&row) {
            Ordering::Equal => {
                CharIdx(line_start + cursor_col.saturating_sub(old.len()) + new.len())
            }
            Ordering::Greater => CharIdx(cursor.0 + new.len() - old.len()),
            Ordering::Less => cursor,
        };
        let group = self.ensure_insert_undo_group(editor);
        editor.commit_active(Transaction::new(
            changes,
            Some(cursor),
            Some(moved),
            Some(group),
            TxOrigin::InsertGroup,
        ))?;
        self.motion_state.curswant = None;
        Ok(true)
    }

    /// Indents a line that was just opened. A line with nothing but the
    /// indent loses it again if nothing is typed on it.
    pub(crate) fn indent_new_line(
        &mut self,
        row: usize,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        if self.indent_by_syntax(row, editor)? {
            let buf = editor.active_buffer();
            let blank = line_content_char_len(buf, row) > 0 && is_line_all_vim_blank(buf, row);
            self.pending_autoindent_row = blank.then_some(row);
        }
        Ok(())
    }

    /// Indents the cursor line again when the key just typed asks for it.
    pub(crate) fn indent_on_typed(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let (row, col) = cursor_row_char_col(editor);
        let line = editor.active_buffer().rope().line(row);
        let before: String = line.chars().take(col).collect();
        if triggered(&editor.active_filetype().unwrap_or_default(), &before) {
            self.indent_by_syntax(row, editor)?;
        }
        Ok(())
    }

    /// A character typed in Insert mode.
    pub(crate) fn insert_typed(
        &mut self,
        ch: char,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        if ch == '\t' {
            return self.insert_tab(editor);
        }
        if !self.autopairs_char(ch, editor)? {
            let mut buf = [0u8; 4];
            self.insert_text(ch.encode_utf8(&mut buf), editor)?;
            if !self.replaying_dot {
                self.active_insert_text.push(ch);
            }
        }
        self.indent_on_typed(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::triggered;

    #[test]
    fn keys_that_indent_again_follow_the_filetype() {
        assert!(triggered("rust", "    }"));
        assert!(!triggered("rust", "    x}"));
        assert!(triggered("rust", "  ("));
        assert!(!triggered("json", "  ("));
        assert!(triggered("python", "    else"));
        assert!(triggered("python", "if x:"));
        assert!(!triggered("rust", "    else"));
        assert!(triggered("lua", "  end"));
        assert!(!triggered("lua", "  x = end"));
        assert!(!triggered("rust", "    "));
    }
}
