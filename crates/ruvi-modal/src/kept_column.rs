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

impl OperatorTarget {
    /// Whether deleting whole lines with this keeps the column. `d}` from a
    /// line's start takes whole lines too, but goes to the text. So does `dis`
    /// on an empty line.
    pub(crate) const fn keeps_column(&self) -> bool {
        match self {
            Self::Motion { motion, .. } => motion.is_linewise(),
            Self::TextObject { spec, .. } => !matches!(spec.kind, TextObjectKind::Sentence),
            _ => true,
        }
    }
}

impl Action {
    /// Whether a change of the text by this says nothing about the column: the
    /// commands that run others leave it to them, and `:` commands place the
    /// cursor themselves.
    const fn changes_text_and_keeps_column(&self) -> bool {
        matches!(
            self,
            Self::FeedKeys(_)
                | Self::PlayMacro { .. }
                | Self::RepeatLastChange(_)
                | Self::SubmitCommand
                | Self::RunEx(_)
        )
    }
}

impl ModalEngine {
    /// Runs `action`, then forgets the column `j` and `k` go back to when the
    /// action left the cursor somewhere else without saying so.
    pub(crate) fn dispatch_action(
        &mut self,
        action: Action,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let state = |engine: &Self, editor: &EditorState| {
            let version = editor.active_buffer().version();
            (engine.motion_state.curswant, version, editor.cursor())
        };
        let keeps_column = action.changes_text_and_keeps_column();
        // A search showed its match before `<CR>`, so the cursor may stay there.
        let submits = action == Action::SubmitCommand;
        let (want, version, cursor) = state(self, editor);
        let outcome = self.run_action(action, editor);
        let (want_after, version_after, cursor_after) = state(self, editor);
        // The command line shows matches as you type: the cursor is not there yet.
        if want.is_none() || want_after != want || self.mode == Mode::Command {
            return outcome;
        }
        let changed = version_after != version;
        let moved = changed || submits || cursor_after != cursor;
        if (changed && !keeps_column) || (moved && !self.is_at_wanted_column(editor)) {
            self.motion_state.curswant = None;
            self.motion_state.visual_curswant = None;
        }
        outcome
    }

    /// Whether the cursor is where the remembered column falls on its line.
    fn is_at_wanted_column(&self, editor: &EditorState) -> bool {
        let Some(want) = self.motion_state.curswant else {
            return true;
        };
        let (row, col) = cursor_row_char_col(editor);
        let line = LineGraphemes::for_line(editor.active_buffer(), row);
        let tabstop = editor.active_window().options.tabstop;
        let at = line.char_col_to_grapheme(col);
        let wanted = line.display_col_to_grapheme(want, tabstop);
        // Past the end of the line, in Insert mode.
        let past_end = at > wanted && want >= line.total_display_width(tabstop);
        at == wanted || past_end
    }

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
