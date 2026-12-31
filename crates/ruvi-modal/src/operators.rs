//! Operators (`d`, `c`, `y`, ...) over motions, text objects and Visual selections.

use super::*;
use crate::motion_edges::{deleted_range, motionless_range};
use ruvi_core::file_lines::{text_end, text_end_byte};

/// The text that `range` takes to a register. Whole lines end with a break,
/// the last line of the file too.
fn text_of_range(buf: &Buffer, range: ResolvedRange) -> String {
    let end = text_end(buf.rope()).0;
    let part = range.start.0.min(end)..range.end.0.min(end);
    let mut text = buf.rope().slice(part).to_string();
    let takes_last_line = range.end_row + 1 >= buf.len_lines();
    if range.shape == RangeShape::Linewise && takes_last_line {
        text.push('\n');
    }
    text
}

impl ModalEngine {
    pub(crate) fn execute_apply_operator(
        &mut self,
        editor: &mut EditorState,
        op: OperatorKind,
        register: Option<RegisterName>,
        count: usize,
        target: OperatorTarget,
    ) -> Result<(), ModalError> {
        // Visual selection operator
        if matches!(target, OperatorTarget::VisualSelection) {
            return self.execute_visual_operator(editor, op, register, count);
        }

        let range = match &target {
            OperatorTarget::Linewise => {
                let (row, _) = cursor_row_char_col(editor);
                let last_row = editor.active_buffer().len_lines().max(1) - 1;
                let end = motions::step_rows_over_folds(
                    editor,
                    row,
                    count.saturating_sub(1).cast_signed(),
                    last_row,
                );
                Some(linewise_range(editor.active_buffer(), row, end))
            }
            OperatorTarget::Motion { motion, count: mc } => {
                let range = resolve_motion_range(*motion, *mc, &op, editor, &mut self.motion_state)
                    .or_else(|| motionless_range(editor, *motion, *mc, &op));
                if op == OperatorKind::Delete {
                    range.map(|range| deleted_range(editor.active_buffer(), range))
                } else {
                    range
                }
            }
            OperatorTarget::TextObject { spec, count: tc } => {
                let n_lines = self.ai_n_lines();
                let range = resolve_text_object(
                    *spec,
                    *tc,
                    n_lines,
                    editor.active_buffer(),
                    editor.cursor(),
                );
                // `mini.ai`: an empty region only makes sense for `c` and `d`.
                if let Some(r) = range
                    && r.start == r.end
                    && matches!(spec.kind, TextObjectKind::Ai { .. })
                    && !matches!(op, OperatorKind::Change | OperatorKind::Delete)
                {
                    self.status_message
                        .show("Textobject region is empty. Nothing is done.".to_owned());
                    return Ok(());
                }
                // `d` on an empty `mini.ai` region deletes nothing but moves inside it.
                if let Some(r) = range
                    && r.start == r.end
                    && matches!(spec.kind, TextObjectKind::Ai { .. })
                    && op == OperatorKind::Delete
                {
                    editor.set_cursor(r.start);
                    return Ok(());
                }
                range
            }
            OperatorTarget::CommentLines => Self::comment_lines_range(editor),
            OperatorTarget::SearchMatch { forward } => self.search_match_range(editor, *forward)?,
            OperatorTarget::VisualSelection => unreachable!(),
        };

        let Some(range) = range else {
            return Ok(());
        };
        let range = motions::extend_range_over_folds(editor, range);

        self.apply_resolved_range_operator(editor, &op, register, count, Some(target), range)
    }

    pub(crate) fn apply_resolved_range_operator(
        &mut self,
        editor: &mut EditorState,
        op: &OperatorKind,
        register: Option<RegisterName>,
        count: usize,
        target: Option<OperatorTarget>,
        range: ResolvedRange,
    ) -> Result<(), ModalError> {
        if let OperatorKind::Hook(hook_id) = &op {
            let Some(hook) = self.operator_hooks.get(hook_id).cloned() else {
                return Err(ModalError::HookError(format!(
                    "unregistered operator hook: {}",
                    hook_id.as_str()
                )));
            };
            let reg_char = register.and_then(|r| match r {
                RegisterName::Named(c) => Some(c),
                _ => None,
            });
            let mut ctx = OperatorContext {
                buffer_id: editor.active_buffer_id(),
                editor,
                range: Some((range.start, range.end)),
                count,
                register: reg_char,
            };
            hook.execute(&mut ctx)?;
            return Ok(());
        }

        match op {
            OperatorKind::Yank => {
                self.yank_resolved_range(editor, register, range);
                if range.shape == RangeShape::Linewise {
                    let row = range.start_row;
                    let (_, col) = cursor_row_char_col(editor);
                    // `yk` keeps the column, `yip` goes to the text's start.
                    let is_object = matches!(target, Some(OperatorTarget::TextObject { .. }));
                    set_cursor_row_char_col(editor, row, if is_object { 0 } else { col });
                } else {
                    editor.set_cursor(range.start);
                    clamp_cursor_to_normal_grapheme(editor);
                }
            }
            OperatorKind::Delete => {
                // `d}` from a line's start takes whole lines too, but goes to the text.
                // So does `dis` on an empty line.
                let keeps_column = match target {
                    Some(OperatorTarget::Motion { motion, .. }) => motion.is_linewise(),
                    Some(OperatorTarget::TextObject { spec, .. }) => {
                        spec.kind != TextObjectKind::Sentence
                    }
                    _ => true,
                };
                self.delete_and_place_cursor(editor, register, range, keeps_column)?;
                if !self.replaying_dot
                    && let Some(t) = target
                {
                    self.last_change = Some(RepeatableEdit::NormalOperator {
                        op: OperatorKind::Delete,
                        register,
                        count,
                        target: t,
                    });
                }
            }
            OperatorKind::Change => {
                if let Some(t) = target {
                    self.change_resolved_range(editor, register, range, t, count)?;
                } else {
                    Self::delete_resolved_range(editor, register, range)?;
                    self.enter_insert_after_change(editor);
                }
            }
            OperatorKind::Indent | OperatorKind::Dedent => {
                let deeper = *op == OperatorKind::Indent;
                self.shift_lines(editor, range.start_row, range.end_row, deeper, 1)?;
                if !self.replaying_dot
                    && let Some(t) = target
                {
                    self.last_change = Some(RepeatableEdit::NormalOperator {
                        op: op.clone(),
                        register,
                        count,
                        target: t,
                    });
                }
            }
            OperatorKind::Case(_) | OperatorKind::Comment | OperatorKind::Missing(_) => {
                let target = target.unwrap_or(OperatorTarget::Linewise);
                self.apply_text_operator(editor, op, count, target, range)?;
            }
            OperatorKind::Hook(_) => unreachable!(),
        }
        Ok(())
    }

    pub(crate) fn enter_insert_after_change(&mut self, editor: &mut EditorState) {
        let gid = editor.next_active_undo_group_id();
        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.status_message.clear();
        self.motion_state.curswant = None;
        self.motion_state.visual_curswant = None;
        if !self.replaying_dot {
            self.active_insert_kind = None;
            self.active_insert_keys.clear();
            self.active_insert_text.clear();
        }
    }

    pub(crate) fn execute_visual_operator(
        &mut self,
        editor: &mut EditorState,
        op: OperatorKind,
        register: Option<RegisterName>,
        count: usize,
    ) -> Result<(), ModalError> {
        if op.rewrites_text() {
            return self.apply_visual_text_operator(editor, op);
        }
        let Some((vis, cur)) = self.take_visual_selection(editor, Mode::Normal) else {
            return Ok(());
        };

        if vis.kind == VisualKind::Block {
            return self.execute_block_visual_operator(
                editor,
                op,
                register,
                count,
                vis.anchor,
                cur,
                vis.block_want_eol,
            );
        }

        let range = visual_linear_range(editor.active_buffer(), vis.kind, vis.anchor, cur);
        let row_span = range.end_row.saturating_sub(range.start_row);
        let col_span = range.end.0.saturating_sub(range.start.0);

        match op {
            OperatorKind::Yank => {
                self.yank_resolved_range(editor, register, range);
                if vis.kind == VisualKind::Line {
                    let lg = LineGraphemes::for_line(editor.active_buffer(), range.start_row);
                    let col = lg.grapheme_to_char_col(lg.first_non_blank_normal_grapheme(), false);
                    set_cursor_row_char_col(editor, range.start_row, col);
                } else {
                    editor.set_cursor(range.start);
                    clamp_cursor_to_normal_grapheme(editor);
                }
            }
            OperatorKind::Delete => {
                self.delete_and_place_cursor(editor, register, range, true)?;
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::VisualEdit {
                        kind: vis.kind,
                        row_span,
                        col_span,
                        op: VisualRepeatOp::Delete,
                    });
                }
            }
            OperatorKind::Change => {
                self.delete_for_visual_change(editor, register, range)?;
                if !self.replaying_dot {
                    self.active_insert_kind = Some(ActiveInsertKind::VisualChange {
                        kind: vis.kind,
                        row_span,
                        col_span,
                    });
                    self.active_insert_keys.clear();
                    self.active_insert_text.clear();
                }
            }
            OperatorKind::Indent | OperatorKind::Dedent => {
                let deeper = op == OperatorKind::Indent;
                self.shift_lines(editor, range.start_row, range.end_row, deeper, count)?;
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::VisualEdit {
                        kind: vis.kind,
                        row_span,
                        col_span,
                        op: if deeper {
                            VisualRepeatOp::Indent(count)
                        } else {
                            VisualRepeatOp::Dedent(count)
                        },
                    });
                }
            }
            OperatorKind::Case(_) | OperatorKind::Comment | OperatorKind::Missing(_) => {
                unreachable!("text operators returned above")
            }
            OperatorKind::Hook(hook_id) => {
                let Some(hook) = self.operator_hooks.get(&hook_id).cloned() else {
                    return Err(ModalError::HookError(format!(
                        "unregistered operator hook: {}",
                        hook_id.as_str()
                    )));
                };
                let mut ctx = OperatorContext {
                    buffer_id: editor.active_buffer_id(),
                    editor,
                    range: Some((range.start, range.end)),
                    count,
                    register: None,
                };
                hook.execute(&mut ctx)?;
            }
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal operator helper carrying block visual command parameters"
    )]
    pub(crate) fn execute_block_visual_operator(
        &mut self,
        editor: &mut EditorState,
        op: OperatorKind,
        register: Option<RegisterName>,
        count: usize,
        anchor: CharIdx,
        cursor: CharIdx,
        want_eol: bool,
    ) -> Result<(), ModalError> {
        let tabstop = editor.active_window().options.tabstop;
        let geom =
            compute_block_geometry(editor.active_buffer(), anchor, cursor, want_eol, tabstop);
        let row_span = geom.max_row.saturating_sub(geom.min_row);
        let col_span = geom.max_dcol.saturating_sub(geom.min_dcol) + 1;

        match op {
            OperatorKind::Yank => {
                let entry = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                editor.yank_to_register(register, entry);
                if !self.macro_recorder.is_replaying() {
                    let buf = editor.active_buffer();
                    let rows = (geom.min_row..=geom.max_row)
                        .filter_map(|r| {
                            let lg = LineGraphemes::for_line(buf, r);
                            block_row_byte_span(&lg, geom.min_dcol, geom.max_dcol, tabstop)
                                .map(|span| (BufferRow(r), vec![span]))
                        })
                        .collect();
                    editor.flash_yank(rows);
                }
                let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
                let g = lg.display_col_to_grapheme(geom.min_dcol, tabstop);
                let c = lg.grapheme_to_char_col(g, false);
                set_cursor_row_char_col(editor, geom.min_row, c);
                self.motion_state.curswant = Some(current_display_col(editor));
            }
            OperatorKind::Delete => {
                let entry = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                self.delete_block(editor, &geom, tabstop, None)?;
                editor.delete_to_register(register, entry, geom.min_row < geom.max_row);
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::VisualEdit {
                        kind: VisualKind::Block,
                        row_span,
                        col_span,
                        op: VisualRepeatOp::Delete,
                    });
                }
            }
            OperatorKind::Change => {
                let entry = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                let gid = editor.next_active_undo_group_id();
                self.delete_block(editor, &geom, tabstop, Some(gid))?;
                editor.delete_to_register(register, entry, geom.min_row < geom.max_row);
                self.mode = Mode::Insert;
                self.insert_undo_group = Some(gid);
                self.pending_autoindent_row = None;
                let anchor_char = cursor_row_char_col(editor).1;
                self.active_insert_keys.clear();
                self.active_insert_text.clear();
                self.active_insert_kind = Some(ActiveInsertKind::BlockInsert(BlockInsertSession {
                    min_row: geom.min_row,
                    max_row: geom.max_row,
                    min_dcol: geom.min_dcol,
                    max_dcol: geom.max_dcol,
                    after: false,
                    want_eol: false,
                    anchor_char_on_min_row: anchor_char,
                    is_change: true,
                    keys: Vec::new(),
                }));
            }
            OperatorKind::Indent => {
                self.shift_lines(editor, geom.min_row, geom.max_row, true, count)?;
            }
            OperatorKind::Dedent => {
                self.shift_lines(editor, geom.min_row, geom.max_row, false, count)?;
            }
            OperatorKind::Case(_) | OperatorKind::Comment | OperatorKind::Missing(_) => {
                unreachable!("`execute_visual_operator` ran them")
            }
            OperatorKind::Hook(hook_id) => {
                let Some(hook) = self.operator_hooks.get(&hook_id).cloned() else {
                    return Err(ModalError::HookError(format!(
                        "unregistered operator hook: {}",
                        hook_id.as_str()
                    )));
                };
                let mut ctx = OperatorContext {
                    buffer_id: editor.active_buffer_id(),
                    editor,
                    range: Some((anchor.min(cursor), anchor.max(cursor))),
                    count,
                    register: None,
                };
                hook.execute(&mut ctx)?;
            }
        }
        Ok(())
    }

    pub(crate) fn yank_resolved_range(
        &self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        range: ResolvedRange,
    ) {
        let buf = editor.active_buffer();
        let text = text_of_range(buf, range);
        let kind = match range.shape {
            RangeShape::Linewise => RegisterKind::Linewise,
            RangeShape::Charwise => RegisterKind::Charwise,
        };
        editor.yank_to_register(
            register,
            RegisterEntry {
                text,
                kind,
                block_width: None,
            },
        );
        // `vim.hl.on_yank()`: flash the yanked text, not during macros.
        if !self.macro_recorder.is_replaying() {
            editor.flash_yank_chars(range.start, range.end);
        }
    }

    pub(crate) fn delete_resolved_range(
        editor: &mut EditorState,
        register: Option<RegisterName>,
        range: ResolvedRange,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let (entry, start_byte, end_byte, new_cursor, is_multiline) = {
            let buf = editor.active_buffer();
            let rope = buf.rope();
            let s_char = range.start.0.min(text_end(rope).0);
            let e_char = range.end.0.min(text_end(rope).0);
            let is_linewise = range.shape == RangeShape::Linewise;
            let text = text_of_range(buf, range);
            let is_multiline = is_linewise || text.contains('\n');
            let entry = RegisterEntry {
                text,
                kind: if is_linewise {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                },
                block_width: None,
            };

            let (sb, eb, new_cur) = if is_linewise {
                let total_lines = buf.len_lines().max(1);
                let sb = rope.line_to_byte(range.start_row);
                let eb = if range.end_row + 1 < total_lines {
                    rope.line_to_byte(range.end_row + 1)
                } else if range.start_row > 0 {
                    // Deleting trailing line(s) at EOF: also remove preceding newline
                    let prev_end = rope.line_to_char(range.start_row - 1)
                        + line_content_char_len(buf, range.start_row - 1);
                    let prev_end_b = rope.char_to_byte(prev_end);
                    return Self::commit_delete_raw(
                        editor,
                        register,
                        entry,
                        prev_end_b,
                        text_end_byte(rope).0,
                        orig_cursor,
                        CharIdx(rope.line_to_char(range.start_row - 1)),
                        true,
                        true,
                    );
                } else {
                    rope.len_bytes()
                };
                (sb, eb, CharIdx(rope.line_to_char(range.start_row)))
            } else {
                (
                    rope.char_to_byte(s_char),
                    rope.char_to_byte(e_char),
                    CharIdx(s_char),
                )
            };
            (entry, sb, eb, new_cur, is_multiline)
        };

        Self::commit_delete_raw(
            editor,
            register,
            entry,
            start_byte,
            end_byte,
            orig_cursor,
            new_cursor,
            is_multiline,
            range.shape == RangeShape::Linewise,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal delete commit helper carrying span, register, and cursor state"
    )]
    pub(crate) fn commit_delete_raw(
        editor: &mut EditorState,
        register: Option<RegisterName>,
        entry: RegisterEntry,
        start_byte: usize,
        end_byte: usize,
        orig_cursor: CharIdx,
        new_cursor: CharIdx,
        is_multiline: bool,
        move_to_first_non_blank: bool,
    ) -> Result<(), ModalError> {
        if start_byte < end_byte {
            let cs = ChangeSet::single(
                Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""),
                editor.active_buffer().rope(),
            )?;
            let tx = Transaction::new(
                cs,
                Some(orig_cursor),
                Some(new_cursor),
                None,
                TxOrigin::User,
            );
            editor.commit_active(tx)?;
        }
        editor.delete_to_register(register, entry, is_multiline);
        if move_to_first_non_blank {
            let (r, _) = cursor_row_char_col(editor);
            let lg = LineGraphemes::for_line(editor.active_buffer(), r);
            let g = lg.first_non_blank_normal_grapheme();
            let c = lg.grapheme_to_char_col(g, false);
            set_cursor_row_char_col(editor, r, c);
        } else {
            clamp_cursor_to_normal_grapheme(editor);
        }
        Ok(())
    }

    pub(crate) fn delete_for_visual_change(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        range: ResolvedRange,
    ) -> Result<(), ModalError> {
        let gid = editor.next_active_undo_group_id();
        let orig_cursor = editor.cursor();
        let (entry, sb, eb, new_cur, is_multiline) = {
            let buf = editor.active_buffer();
            let rope = buf.rope();
            let s_char = range.start.0.min(text_end(rope).0);
            let e_char = range.end.0.min(text_end(rope).0);
            let is_linewise = range.shape == RangeShape::Linewise;
            let text = text_of_range(buf, range);
            let entry = RegisterEntry {
                text,
                kind: if is_linewise {
                    RegisterKind::Linewise
                } else {
                    RegisterKind::Charwise
                },
                block_width: None,
            };
            let (sb, eb, cur) = if is_linewise {
                let line_start = rope.line_to_char(range.start_row);
                let end_content =
                    rope.line_to_char(range.end_row) + line_content_char_len(buf, range.end_row);
                (
                    rope.char_to_byte(line_start),
                    rope.char_to_byte(end_content),
                    CharIdx(line_start),
                )
            } else {
                (
                    rope.char_to_byte(s_char),
                    rope.char_to_byte(e_char),
                    CharIdx(s_char),
                )
            };
            (entry, sb, eb, cur, is_linewise)
        };

        if sb < eb {
            let cs = ChangeSet::single(
                Edit::new(ByteIdx(sb), ByteIdx(eb), ""),
                editor.active_buffer().rope(),
            )?;
            let tx = Transaction::new(
                cs,
                Some(orig_cursor),
                Some(new_cur),
                Some(gid),
                TxOrigin::InsertGroup,
            );
            editor.commit_active(tx)?;
        } else {
            editor.set_cursor(new_cur);
        }
        editor.delete_to_register(register, entry, is_multiline);
        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.motion_state.curswant = None;
        Ok(())
    }

    pub(crate) fn change_resolved_range(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        range: ResolvedRange,
        target: OperatorTarget,
        count: usize,
    ) -> Result<(), ModalError> {
        let gid = editor.next_active_undo_group_id();
        let orig_cursor = editor.cursor();

        if range.shape == RangeShape::Linewise {
            // `cc` / `c` + linewise motion: preserve indent on `start_row`, delete `start_row..=end_row` content
            let (entry, sb, eb, indent, new_cur) = {
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let indent = leading_indent_string(buf, range.start_row);
                let text = text_of_range(buf, range);
                let entry = RegisterEntry {
                    text,
                    kind: RegisterKind::Linewise,
                    block_width: None,
                };
                let line_start = rope.line_to_char(range.start_row);
                let end_content =
                    rope.line_to_char(range.end_row) + line_content_char_len(buf, range.end_row);
                (
                    entry,
                    rope.char_to_byte(line_start),
                    rope.char_to_byte(end_content),
                    indent,
                    CharIdx(line_start),
                )
            };
            let indent_chars = indent.chars().count();
            let cs = ChangeSet::single(
                Edit::new(ByteIdx(sb), ByteIdx(eb), indent.clone()),
                editor.active_buffer().rope(),
            )?;
            let tx = Transaction::new(
                cs,
                Some(orig_cursor),
                Some(CharIdx(new_cur.0 + indent_chars)),
                Some(gid),
                TxOrigin::InsertGroup,
            );
            editor.commit_active(tx)?;
            editor.delete_to_register(register, entry, true);
            self.mode = Mode::Insert;
            self.insert_undo_group = Some(gid);
            self.pending_autoindent_row = if indent.is_empty() {
                None
            } else {
                Some(range.start_row)
            };
            self.indent_new_line(range.start_row, editor)?;
        } else {
            let (entry, sb, eb, new_cur, is_multi) = {
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let s_char = range.start.0.min(text_end(rope).0);
                let e_char = range.end.0.min(text_end(rope).0);
                let text = rope.slice(s_char..e_char).to_string();
                let is_multi = text.contains('\n');
                let entry = RegisterEntry {
                    text,
                    kind: RegisterKind::Charwise,
                    block_width: None,
                };
                (
                    entry,
                    rope.char_to_byte(s_char),
                    rope.char_to_byte(e_char),
                    CharIdx(s_char),
                    is_multi,
                )
            };
            if sb < eb {
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(sb), ByteIdx(eb), ""),
                    editor.active_buffer().rope(),
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(new_cur),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
            } else {
                editor.set_cursor(new_cur);
            }
            editor.delete_to_register(register, entry, is_multi);
            self.mode = Mode::Insert;
            self.insert_undo_group = Some(gid);
            self.pending_autoindent_row = None;
        }

        self.motion_state.curswant = None;
        if !self.replaying_dot {
            self.active_insert_keys.clear();
            self.active_insert_text.clear();
            self.active_insert_kind = Some(ActiveInsertKind::ChangeTarget {
                register,
                count,
                target,
            });
        }
        Ok(())
    }
}
