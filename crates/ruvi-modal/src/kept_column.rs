//! Neovim's `nostartofline`: a command that takes whole lines keeps the
//! cursor's column.

use super::*;

impl MotionKind {
    /// `true` when an operator with this motion takes whole lines.
    pub(crate) const fn is_linewise(self) -> bool {
        matches!(
            self,
            Self::Down
                | Self::Up
                | Self::FirstNonBlankDown
                | Self::FirstNonBlankUp
                | Self::FirstNonBlankLine
                | Self::BufferStart(_)
                | Self::BufferEnd(_)
                | Self::PercentFile
                | Self::WindowTop
                | Self::WindowMiddle
                | Self::WindowBottom
        )
    }
}

impl ModalEngine {
    /// The screen column Neovim remembers for the cursor. On a tab in Normal
    /// mode that is the tab's last cell, not its first.
    pub(crate) fn column_to_keep(&self, editor: &EditorState) -> usize {
        let (row, col) = cursor_row_char_col(editor);
        let line = LineGraphemes::for_line(editor.active_buffer(), row);
        let tabstop = editor.active_window().options.tabstop;
        let grapheme = line.char_col_to_grapheme(col);
        let (start, end) = line.grapheme_display_bounds(grapheme, tabstop);
        let want = self.motion_state.curswant.unwrap_or(start);
        let on_tab = editor.active_buffer().rope().line(row).get_char(col) == Some('\t');
        if on_tab && want == start {
            end.saturating_sub(1)
        } else {
            want
        }
    }

    /// Puts the cursor on `row`, at the column that [`Self::column_to_keep`] gave.
    pub(crate) fn go_to_kept_column(&mut self, editor: &mut EditorState, row: usize, want: usize) {
        let line = LineGraphemes::for_line(editor.active_buffer(), row);
        let tabstop = editor.active_window().options.tabstop;
        let grapheme = line.display_col_to_grapheme(want, tabstop);
        let col = line.grapheme_to_char_col(grapheme.min(line.max_normal_grapheme()), false);
        set_cursor_row_char_col(editor, row, col);
        self.motion_state.curswant = Some(want);
    }

    /// Neovim's `nostartofline`: deleting whole lines keeps the cursor's column.
    pub(crate) fn delete_and_place_cursor(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        range: ResolvedRange,
        keeps_column: bool,
    ) -> Result<(), ModalError> {
        let want = self.column_to_keep(editor);
        Self::delete_resolved_range(editor, register, range)?;
        if keeps_column && range.shape == RangeShape::Linewise {
            let (row, _) = cursor_row_char_col(editor);
            self.go_to_kept_column(editor, row, want);
            // On a shorter line, `j` goes on from where the cursor is.
            self.motion_state.curswant = Some(current_display_col(editor));
        }
        Ok(())
    }
}
