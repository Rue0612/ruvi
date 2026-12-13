//! Glue for the editing kit: `mini.ai` Visual selection, `mini.surround` and autopairs.

use super::*;

impl ModalEngine {
    /// `mini.ai` in Visual mode: the selection is the reference region, so
    /// repeating `a(`/`i(` grows it. No region leaves Visual mode.
    pub(crate) fn select_visual_ai_object(
        &mut self,
        id: char,
        inner: bool,
        search: AiSearch,
        count: usize,
        editor: &mut EditorState,
    ) {
        let Some(vis) = self.visual.as_ref() else {
            return;
        };
        let cur = editor.cursor();
        let (from, to) = if vis.anchor <= cur {
            (vis.anchor, cur)
        } else {
            (cur, vis.anchor)
        };
        let range = motions::resolve_ai_object(
            editor.active_buffer(),
            id,
            inner,
            search,
            count,
            self.ai_n_lines(),
            (from, Some(to)),
        );
        let Some(range) = range else {
            self.finish_visual_to_normal(editor);
            return;
        };
        let end = if range.end > range.start {
            CharIdx(range.end.0 - 1)
        } else {
            range.start
        };
        if let Some(ref mut vis) = self.visual {
            vis.anchor = range.start;
            vis.block_want_eol = false;
        }
        editor.set_cursor(end);
    }

    /// `mini.ai` search range when `ai` textobjects are on.
    pub(crate) fn ai_n_lines(&self) -> usize {
        self.motion_state
            .ai_n_lines
            .unwrap_or(motions::DEFAULT_AI_N_LINES)
    }

    /// `sa{motion}`: the operator resolved its target; now wait for the
    /// surrounding char instead of applying it.
    pub(crate) fn take_surround_add_target(&mut self, actions: Vec<Action>) -> Vec<Action> {
        let mut out = Vec::with_capacity(actions.len());
        for action in actions {
            match action {
                Action::ApplyOperator {
                    op: OperatorKind::Hook(ref id),
                    target,
                    ..
                } if id.as_str() == grammar::SURROUND_ADD_HOOK => {
                    self.grammar.surround_add = Some(target);
                    self.grammar.literal_arg = Some(grammar::LiteralArg::SurroundAddChar);
                }
                other => out.push(other),
            }
        }
        out
    }

    /// `s` waits for `a`/`d`/`r` when `mini.surround` keys are on.
    pub(crate) fn is_surround_prefix(&self, key: KeyPress) -> bool {
        self.grammar.surround
            && key == KeyPress::char('s')
            && self.grammar.pending_op.is_none()
            && matches!(self.mode, Mode::Normal | Mode::Visual(_))
    }

    /// Turns `mini.surround` keys (`sa`, `sd`, `sr`) on (`Some(n_lines)`) or off.
    pub fn set_surround(&mut self, n_lines: Option<usize>) {
        self.grammar.surround = n_lines.is_some();
        self.surround_n_lines = n_lines.unwrap_or(DEFAULT_SURROUND_N_LINES);
    }

    /// Turns Insert-mode auto pairs (`nvim-autopairs` defaults) on or off.
    pub const fn set_autopairs(&mut self, enabled: bool) {
        self.autopairs = enabled;
    }

    /// Cursor line, byte column and filetype when auto pairs apply now.
    /// Like the plugin, they stay off while a macro records or runs.
    pub(crate) fn autopairs_context(
        &self,
        editor: &EditorState,
    ) -> Option<(String, usize, String)> {
        if !self.autopairs
            || self.mode != Mode::Insert
            || self.macro_recorder.is_recording()
            || self.macro_recorder.is_replaying()
            || matches!(
                self.active_insert_kind,
                Some(ActiveInsertKind::BlockInsert(_))
            )
        {
            return None;
        }
        let (row, char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let content = line_content_char_len(buf, row);
        let line: String = buf.rope().line(row).chars().take(content).collect();
        let byte_col = line
            .char_indices()
            .nth(char_col)
            .map_or(line.len(), |(b, _)| b);
        Some((line, byte_col, editor.active_filetype().unwrap_or_default()))
    }

    /// Starts a new undo step inside the Insert session (`<C-g>u`).
    pub(crate) fn break_insert_undo(&mut self, editor: &mut EditorState) {
        if self.insert_undo_group.is_some() && !self.replaying_dot {
            self.insert_undo_group = Some(editor.next_active_undo_group_id());
        }
    }

    /// Moves the cursor `n` characters right (or left) along the current line.
    pub(crate) fn shift_insert_cursor(editor: &mut EditorState, right: bool, n: usize) {
        let (row, col) = cursor_row_char_col(editor);
        let col = if right {
            col + n
        } else {
            col.saturating_sub(n)
        };
        set_cursor_row_char_col(editor, row, col);
    }

    /// Types `ch` through the auto pairs rules; `false` when no rule applied.
    pub(crate) fn autopairs_char(
        &mut self,
        ch: char,
        editor: &mut EditorState,
    ) -> Result<bool, ModalError> {
        let Some((line, col, ft)) = self.autopairs_context(editor) else {
            return Ok(false);
        };
        match autopairs::on_char(&line, col, ch, &ft) {
            autopairs::CharEdit::Plain => return Ok(false),
            autopairs::CharEdit::MoveRight(n) => {
                Self::shift_insert_cursor(editor, true, n);
                self.motion_state.curswant = None;
            }
            autopairs::CharEdit::Pair {
                text,
                back,
                break_undo,
            } => {
                if break_undo {
                    self.break_insert_undo(editor);
                }
                self.insert_text(&text, editor)?;
                Self::shift_insert_cursor(editor, false, back);
                if break_undo {
                    self.break_insert_undo(editor);
                }
            }
            autopairs::CharEdit::AfterQuote { end_pair, at } => {
                let mut buf = [0u8; 4];
                self.insert_text(ch.encode_utf8(&mut buf), editor)?;
                let gid = self.ensure_insert_undo_group(editor);
                let (row, _) = cursor_row_char_col(editor);
                let cursor = editor.cursor();
                let rope = editor.active_buffer().rope();
                let byte = rope.line_to_byte(row) + at;
                let cs =
                    ChangeSet::single(Edit::new(ByteIdx(byte), ByteIdx(byte), end_pair), rope)?;
                let tx = Transaction::new(
                    cs,
                    Some(cursor),
                    Some(cursor),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
            }
        }
        if !self.replaying_dot {
            self.active_insert_text.push(ch);
        }
        Ok(true)
    }

    /// `<BS>` between a pair deletes both halves; `false` when not in a pair.
    pub(crate) fn autopairs_backspace(
        &mut self,
        editor: &mut EditorState,
    ) -> Result<bool, ModalError> {
        let Some((line, col, ft)) = self.autopairs_context(editor) else {
            return Ok(false);
        };
        let Some((before, after)) = autopairs::on_backspace(&line, col, &ft) else {
            return Ok(false);
        };
        let gid = self.ensure_insert_undo_group(editor);
        let cursor = editor.cursor();
        let rope = editor.active_buffer().rope();
        let start = cursor.0.saturating_sub(before);
        let end = (cursor.0 + after).min(rope.len_chars());
        let cs = ChangeSet::single(
            Edit::new(
                ByteIdx(rope.char_to_byte(start)),
                ByteIdx(rope.char_to_byte(end)),
                "",
            ),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(cursor),
            Some(CharIdx(start)),
            Some(gid),
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.pending_autoindent_row = None;
        self.motion_state.curswant = None;
        if !self.replaying_dot {
            let _ = self.active_insert_text.pop();
        }
        Ok(true)
    }

    /// `<CR>` between a pair opens an indented line between both halves.
    pub(crate) fn autopairs_enter(&mut self, editor: &mut EditorState) -> Result<bool, ModalError> {
        let Some((line, col, ft)) = self.autopairs_context(editor) else {
            return Ok(false);
        };
        let Some(opens_block) = autopairs::on_enter(&line, col, &ft) else {
            return Ok(false);
        };
        self.break_insert_undo(editor);
        let (row, _) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let indent = leading_indent_string(buf, row);
        let mut middle = indent.clone();
        if opens_block {
            let opts = buf.options();
            if opts.expandtab {
                let tabstop = editor.active_window().options.tabstop.max(1);
                let width = if opts.shiftwidth == 0 {
                    tabstop
                } else {
                    opts.shiftwidth
                };
                middle.push_str(&" ".repeat(usize::from(width)));
            } else {
                middle.push('\t');
            }
        }
        let middle_chars = middle.chars().count();
        self.insert_text(&format!("\n{middle}\n{indent}"), editor)?;
        set_cursor_row_char_col(editor, row + 1, middle_chars);
        self.pending_autoindent_row = (!middle.is_empty()).then_some(row + 1);
        if !self.replaying_dot {
            self.active_insert_text.push('\n');
        }
        Ok(true)
    }

    /// Runs a `mini.surround` action and records it for `.`.
    pub(crate) fn execute_surround(
        &mut self,
        action: Action,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let done = match &action {
            Action::SurroundAdd { target, ch, count } => {
                self.surround_add(editor, target.clone(), *ch, *count)?
            }
            Action::SurroundDelete { ch, search, count } => {
                self.surround_change(editor, *ch, None, *search, *count)?
            }
            Action::SurroundReplace {
                input,
                output,
                search,
                count,
            } => self.surround_change(editor, *input, Some(*output), *search, *count)?,
            _ => false,
        };
        if done && !self.replaying_dot {
            // A Visual `sa` repeats on the same-size text, like Vim's `.` after Visual ops.
            self.last_change = Some(RepeatableEdit::Surround(Box::new(action)));
        }
        Ok(())
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn surround_add(
        &mut self,
        editor: &mut EditorState,
        target: OperatorTarget,
        ch: char,
        count: usize,
    ) -> Result<bool, ModalError> {
        let Some((left, right)) = ai::surround_output(ch) else {
            self.finish_visual_to_normal_if_active(editor);
            self.status_message = Some(format!(
                "Surrounding '{ch}' asks for text, which Ruvi does not support yet."
            ));
            return Ok(false);
        };
        let (left, right) = (left.repeat(count), right.repeat(count));
        // First and last char to surround, and whether the text was linewise.
        let (first, last, linewise) = match &target {
            OperatorTarget::VisualSelection => {
                let Some(vis) = self.visual.as_ref() else {
                    return Ok(false);
                };
                let cur = editor.cursor();
                let (a, b) = if vis.anchor <= cur {
                    (vis.anchor, cur)
                } else {
                    (cur, vis.anchor)
                };
                let linewise = vis.kind == VisualKind::Line;
                self.finish_visual_to_normal(editor);
                (a, b, linewise)
            }
            OperatorTarget::Motion { motion, count: mc } => {
                let Some(range) = resolve_motion_range(
                    *motion,
                    *mc,
                    &OperatorKind::Yank,
                    editor,
                    &mut self.motion_state,
                ) else {
                    return Ok(false);
                };
                let Some(last) = range
                    .end
                    .0
                    .checked_sub(1)
                    .filter(|_| range.end > range.start)
                else {
                    return Ok(false);
                };
                (
                    range.start,
                    CharIdx(last),
                    range.shape == RangeShape::Linewise,
                )
            }
            OperatorTarget::TextObject { spec, count: tc } => {
                let Some(range) = resolve_text_object(
                    *spec,
                    *tc,
                    self.ai_n_lines(),
                    editor.active_buffer(),
                    editor.cursor(),
                ) else {
                    return Ok(false);
                };
                let Some(last) = range
                    .end
                    .0
                    .checked_sub(1)
                    .filter(|_| range.end > range.start)
                else {
                    return Ok(false);
                };
                (
                    range.start,
                    CharIdx(last),
                    range.shape == RangeShape::Linewise,
                )
            }
            OperatorTarget::Linewise => return Ok(false),
        };
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let (first_row, mut first_col) = motions::char_idx_to_row_char_col(buf, first);
        let (last_row, mut last_col) = motions::char_idx_to_row_char_col(buf, last);
        let first_len = line_content_char_len(buf, first_row);
        let last_len = line_content_char_len(buf, last_row);
        if linewise {
            // Like `mini.surround`: from the first non-blank to the last non-blank.
            let line = ai::line_content(buf, first_row);
            first_col = line.chars().take_while(|c| c.is_whitespace()).count();
            let line = ai::line_content(buf, last_row);
            let trimmed = line.trim_end().chars().count();
            last_col = trimmed.saturating_sub(1);
        }
        let first_col = first_col.min(first_len);
        // Insert after the last char; on a line break, after the line's last char.
        let after_last = if last_len == 0 {
            0
        } else {
            last_col.min(last_len - 1) + 1
        };
        let left_at = rope.line_to_char(first_row) + first_col;
        let right_at = rope.line_to_char(last_row) + after_last;
        let edits = vec![
            Edit::new(
                ByteIdx(rope.char_to_byte(left_at)),
                ByteIdx(rope.char_to_byte(left_at)),
                left.clone(),
            ),
            Edit::new(
                ByteIdx(rope.char_to_byte(right_at)),
                ByteIdx(rope.char_to_byte(right_at)),
                right,
            ),
        ];
        let cursor_after = CharIdx(left_at + left.chars().count());
        self.commit_surround_edits(editor, edits, cursor_after)?;
        Ok(true)
    }

    pub(crate) fn surround_change(
        &mut self,
        editor: &mut EditorState,
        input: char,
        output: Option<char>,
        search: AiSearch,
        count: usize,
    ) -> Result<bool, ModalError> {
        let new_parts = match output {
            Some(ch) => {
                let Some(parts) = ai::surround_output(ch) else {
                    self.status_message = Some(format!(
                        "Surrounding '{ch}' asks for text, which Ruvi does not support yet."
                    ));
                    return Ok(false);
                };
                parts
            }
            None => (String::new(), String::new()),
        };
        let buf = editor.active_buffer();
        let cursor = motions::char_to_ai_pos(buf, editor.cursor());
        let Some(found) =
            ai::find_surrounding(buf, input, search, count, self.surround_n_lines, cursor)
        else {
            let method = match search {
                AiSearch::Next => "next",
                AiSearch::Prev => "prev",
                AiSearch::Cover | AiSearch::CoverOrNext => "cover",
            };
            let times = if count > 1 {
                count.to_string()
            } else {
                String::new()
            };
            self.status_message = Some(format!(
                "No surrounding \"{times}{input}\" found within {} lines and `search_method = '{method}'`.",
                self.surround_n_lines
            ));
            return Ok(false);
        };
        let rope = buf.rope();
        let range = |r: ai::AiRegion| {
            let start = motions::ai_pos_to_char(buf, r.from, false);
            let end =
                r.to.map_or(start, |t| motions::ai_pos_to_char(buf, t, true));
            (rope.char_to_byte(start.0), rope.char_to_byte(end.0), start)
        };
        let (ls, le, left_start) = range(found.left);
        let (rs, re, _) = range(found.right);
        let edits = vec![
            Edit::new(ByteIdx(ls), ByteIdx(le), new_parts.0.clone()),
            Edit::new(ByteIdx(rs), ByteIdx(re), new_parts.1),
        ];
        let cursor_after = CharIdx(left_start.0 + new_parts.0.chars().count());
        self.commit_surround_edits(editor, edits, cursor_after)?;
        Ok(true)
    }

    pub(crate) fn commit_surround_edits(
        &mut self,
        editor: &mut EditorState,
        edits: Vec<Edit>,
        cursor_after: CharIdx,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let cs = ChangeSet::from_edits(edits, editor.active_buffer().rope())?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(cursor_after),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        editor.set_cursor(cursor_after);
        clamp_cursor_to_normal_grapheme(editor);
        Ok(())
    }
}
