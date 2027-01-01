//! Indentation by `expandtab`, `shiftwidth` and `tabstop`, as Neovim does it
//! with its default `smarttab` and `softtabstop=0`: `<Tab>` and `<BS>` work by
//! `shiftwidth` in a line's indent, `<Tab>` works by `tabstop` after text.

use ruvi_core::display_map::grapheme_display_width;
use ruvi_core::file_lines::text_end;
use unicode_segmentation::UnicodeSegmentation;

use super::*;

mod syntax;

/// The options that shape indentation in the active window's buffer.
#[derive(Clone, Copy)]
pub(crate) struct IndentOptions {
    pub(super) expandtab: bool,
    pub(super) tabstop: usize,
    pub(super) shiftwidth: usize,
}

impl IndentOptions {
    pub(crate) fn of(editor: &EditorState) -> Self {
        let options = editor.active_buffer().options();
        let tabstop = usize::from(editor.active_window().options.tabstop.max(1));
        let shiftwidth = match options.shiftwidth {
            0 => tabstop,
            width => usize::from(width),
        };
        Self {
            expandtab: options.expandtab,
            tabstop,
            shiftwidth,
        }
    }

    /// Screen columns that `text` takes from the start of a line.
    fn columns(self, text: &str) -> usize {
        self.column_after(0, text)
    }

    /// The screen column after `text`, which starts at column `from`.
    pub(crate) fn column_after(self, from: usize, text: &str) -> usize {
        text.graphemes(true).fold(from, |col, grapheme| {
            col + grapheme_display_width(grapheme, col, self.tabstop)
        })
    }

    /// Blanks that cover the columns `from..to`: tabs first, unless `expandtab`.
    pub(crate) fn blanks(self, from: usize, to: usize) -> String {
        let mut col = from;
        let mut blanks = String::new();
        while !self.expandtab && col - col % self.tabstop + self.tabstop <= to {
            blanks.push('\t');
            col += self.tabstop - col % self.tabstop;
        }
        blanks.extend(std::iter::repeat_n(' ', to.saturating_sub(col)));
        blanks
    }

    /// The indent `levels` shift widths deeper than `indent`, or shallower.
    pub(crate) fn shifted(self, indent: &str, levels: usize, deeper: bool) -> String {
        let cols = self.columns(indent);
        let shift = self.shiftwidth.saturating_mul(levels);
        let target = if deeper {
            cols.saturating_add(shift)
        } else {
            cols.saturating_sub(shift)
        };
        self.blanks(0, target)
    }

    /// The indent moved to the next multiple of `shiftwidth`.
    pub(crate) fn rounded(self, indent: &str, deeper: bool) -> String {
        let cols = self.columns(indent);
        let stop = if deeper {
            cols / self.shiftwidth + 1
        } else {
            cols.saturating_sub(1) / self.shiftwidth
        };
        self.blanks(0, stop * self.shiftwidth)
    }

    /// What `<Tab>` types after the text `before`.
    pub(crate) fn tab_after(self, before: &str) -> String {
        if !self.expandtab {
            return "\t".to_owned();
        }
        let col = self.columns(before);
        " ".repeat(self.tabstop - col % self.tabstop)
    }
}

pub(crate) fn is_blank(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

/// The cursor line up to the cursor.
pub(crate) fn text_before_cursor(editor: &EditorState) -> String {
    let (row, col) = cursor_row_char_col(editor);
    editor
        .active_buffer()
        .rope()
        .line(row)
        .chars()
        .take(col)
        .collect()
}

impl ModalEngine {
    /// Replaces the `count` characters before the cursor with `text`.
    pub(crate) fn replace_before_cursor(
        &mut self,
        count: usize,
        text: &str,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let gid = self.ensure_insert_undo_group(editor);
        if !text.is_empty() {
            self.pending_autoindent_row = None;
        }
        let cursor = editor.cursor();
        let rope = editor.active_buffer().rope();
        let clamped = cursor.0.min(text_end(rope).0);
        let start = clamped.saturating_sub(count);
        let inserted_chars = text.chars().count();
        let new_cursor = CharIdx(start + inserted_chars);

        let cs = ChangeSet::single(
            Edit::new(
                ByteIdx(rope.char_to_byte(start)),
                ByteIdx(rope.char_to_byte(clamped)),
                text,
            ),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(CharIdx(clamped)),
            Some(new_cursor),
            Some(gid),
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.motion_state.curswant = None;
        Ok(())
    }

    /// `<Tab>` in Insert mode.
    pub(crate) fn insert_tab(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let options = IndentOptions::of(editor);
        let before = text_before_cursor(editor);
        let in_indent = before.chars().all(is_blank);
        let rewrites_indent = in_indent && options.shiftwidth != options.tabstop;
        let (replaced, text) = if !options.expandtab && !rewrites_indent {
            (0, "\t".to_owned())
        } else {
            let width = if in_indent {
                options.shiftwidth
            } else {
                options.tabstop
            };
            let col = options.columns(&before);
            let target = col - col % width + width;
            // Without `expandtab`, the blanks before the cursor become tabs too.
            let kept = if options.expandtab {
                before.as_str()
            } else {
                before.trim_end_matches(is_blank)
            };
            let replaced = before[kept.len()..].chars().count();
            (replaced, options.blanks(options.columns(kept), target))
        };
        self.replace_before_cursor(replaced, &text, editor)?;
        if !self.replaying_dot {
            let typed = self.active_insert_text.len().saturating_sub(replaced);
            self.active_insert_text.truncate(typed);
            self.active_insert_text.push_str(&text);
        }
        Ok(())
    }

    /// `<BS>` inside a line's indent goes back one `shiftwidth`. Returns `false`
    /// anywhere else, where `<BS>` deletes one character.
    pub(crate) fn backspace_indent(
        &mut self,
        editor: &mut EditorState,
    ) -> Result<bool, ModalError> {
        let options = IndentOptions::of(editor);
        let before = text_before_cursor(editor);
        if before.is_empty() || !before.chars().all(is_blank) {
            return Ok(false);
        }
        let target = (options.columns(&before) - 1) / options.shiftwidth * options.shiftwidth;
        let mut kept = before.len();
        while options.columns(&before[..kept]) > target {
            kept -= 1;
        }
        let padding = " ".repeat(target - options.columns(&before[..kept]));
        let removed = before.len() - kept;
        let (row, _) = cursor_row_char_col(editor);
        let pending = self
            .pending_autoindent_row
            .filter(|&r| r == row && target > 0);
        self.replace_before_cursor(removed, &padding, editor)?;
        self.pending_autoindent_row = pending;
        if !self.replaying_dot {
            let typed = self.active_insert_text.len().saturating_sub(removed);
            self.active_insert_text.truncate(typed);
        }
        Ok(true)
    }
}
