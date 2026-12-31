//! Insert mode: entering, typing, newlines, Visual-block insert and leaving.

use super::*;

impl ModalEngine {
    pub(crate) fn enter_insert(
        &mut self,
        pos: InsertPos,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let orig_cursor = editor.cursor();
        let gid = editor.next_active_undo_group_id();

        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.status_message.clear();
        self.motion_state.curswant = None;
        self.motion_state.visual_curswant = None;

        self.typing = insert_keys::Typing::default();
        self.typing.replaced = (pos == InsertPos::Replace).then(Vec::new);

        match pos {
            InsertPos::ColumnZero => set_cursor_row_char_col(editor, row, 0),
            InsertPos::LastInsert => {
                if let Some(last) = editor.active_buffer().mark(insert_keys::LAST_INSERT_MARK) {
                    editor.set_cursor(editor.active_buffer().point_to_char(last));
                }
            }
            InsertPos::Before | InsertPos::Replace => {
                let lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let g_col = lg.char_col_to_grapheme(cur_char_col);
                let char_col = lg.grapheme_to_char_col(g_col, true);
                set_cursor_row_char_col(editor, row, char_col);
            }
            InsertPos::After => {
                let lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let g_col = lg.char_col_to_grapheme(cur_char_col);
                let target_g = if lg.is_empty() {
                    0
                } else {
                    (g_col + 1).min(lg.len())
                };
                let char_col = lg.grapheme_to_char_col(target_g, true);
                set_cursor_row_char_col(editor, row, char_col);
            }
            InsertPos::LineStart => {
                let lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let target_g = lg.first_non_blank_insert_grapheme();
                let char_col = lg.grapheme_to_char_col(target_g, true);
                set_cursor_row_char_col(editor, row, char_col);
            }
            InsertPos::LineEnd => {
                let lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let char_col = lg.grapheme_to_char_col(lg.len(), true);
                set_cursor_row_char_col(editor, row, char_col);
            }
            InsertPos::NewLineBelow => {
                let buf = editor.active_buffer();
                let indent = leading_indent_string(buf, row);
                let line_start_char = buf.rope().line_to_char(row);
                let content_chars = line_content_char_len(buf, row);
                let ins_char = line_start_char + content_chars;
                let ins_byte = buf.rope().char_to_byte(ins_char);
                let insertion = format!("\n{indent}");
                let new_cursor = CharIdx(ins_char + 1 + indent.chars().count());
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), insertion),
                    buf.rope(),
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(new_cursor),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
                if !indent.is_empty() {
                    self.pending_autoindent_row = Some(row + 1);
                }
                self.indent_new_line(row + 1, editor)?;
            }
            InsertPos::NewLineAbove => {
                let buf = editor.active_buffer();
                let indent = leading_indent_string(buf, row);
                let ins_char = buf.rope().line_to_char(row);
                let ins_byte = buf.rope().char_to_byte(ins_char);
                let insertion = format!("{indent}\n");
                let new_cursor = CharIdx(ins_char + indent.chars().count());
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), insertion),
                    buf.rope(),
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(new_cursor),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
                if !indent.is_empty() {
                    self.pending_autoindent_row = Some(row);
                }
                self.indent_new_line(row, editor)?;
            }
        }

        Ok(())
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn exit_insert(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        self.unselect(editor);
        let gid = self.insert_undo_group.take();
        let insert_kind = self.active_insert_kind.take();
        let mut insert_keys = std::mem::take(&mut self.active_insert_keys);
        let insert_text = std::mem::take(&mut self.active_insert_text);

        if let Some(ActiveInsertKind::Normal { pos, count }) = insert_kind
            && count > 1
        {
            let typed_end = insert_keys
                .iter()
                .rposition(|&k| {
                    k == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE) || k == KeyPress::ctrl('[')
                })
                .unwrap_or(insert_keys.len());
            let typed_keys = &insert_keys[..typed_end];
            let saved_replaying = self.replaying_dot;
            self.mode = Mode::Insert;
            self.insert_undo_group = gid;
            self.replaying_dot = true;
            for _ in 1..count {
                if matches!(pos, InsertPos::NewLineBelow | InsertPos::NewLineAbove) {
                    self.enter_insert_newline_step(editor, gid)?;
                }
                for &kp in typed_keys {
                    let ctx = build_scope_ctx(editor);
                    let actions = self.handle_key(kp, &ctx);
                    for a in actions {
                        self.dispatch_action(a, editor)?;
                    }
                }
            }
            self.replaying_dot = saved_replaying;
            self.insert_undo_group = None;
        }

        let ai_row = self.pending_autoindent_row.take();
        self.mode = Mode::Normal;
        self.typing = insert_keys::Typing::default();
        insert_keys::mark_last_insert(editor);

        if !insert_text.is_empty() && !self.replaying_dot {
            self.last_inserted = Some(insert_text.clone());
        }

        if let Some(target_row) = ai_row {
            let (cur_row, _) = cursor_row_char_col(editor);
            if cur_row == target_row {
                let buf = editor.active_buffer();
                let content_chars = line_content_char_len(buf, cur_row);
                if content_chars > 0 && is_line_all_vim_blank(buf, cur_row) {
                    let line_start_char = buf.rope().line_to_char(cur_row);
                    let start_byte = buf.rope().char_to_byte(line_start_char);
                    let end_byte = buf.rope().char_to_byte(line_start_char + content_chars);
                    let cur = editor.cursor();
                    let cs = ChangeSet::single(
                        Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""),
                        buf.rope(),
                    )?;
                    let tx = Transaction::new(
                        cs,
                        Some(cur),
                        Some(CharIdx(line_start_char)),
                        gid,
                        TxOrigin::InsertGroup,
                    );
                    editor.commit_active(tx)?;
                }
            }
        }

        // Handle Block `I` / `A` / `c` replication across `min_row + 1 ..= max_row`
        if let Some(ActiveInsertKind::BlockInsert(mut session)) = insert_kind {
            self.finish_block_insert(editor, &session, &insert_text, gid)?;
            if !self.replaying_dot {
                if !insert_keys
                    .iter()
                    .any(|k| *k == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE))
                {
                    insert_keys.push(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
                }
                session.keys = insert_keys;
                let op = if session.is_change {
                    VisualRepeatOp::BlockChange { keys: session.keys }
                } else {
                    VisualRepeatOp::BlockInsert {
                        after: session.after,
                        want_eol: session.want_eol,
                        keys: session.keys,
                    }
                };
                self.last_change = Some(RepeatableEdit::VisualEdit {
                    kind: VisualKind::Block,
                    row_span: session.max_row.saturating_sub(session.min_row),
                    col_span: session.max_dcol.saturating_sub(session.min_dcol) + 1,
                    op,
                });
            }
            return Ok(());
        }

        if !self.replaying_dot
            && let Some(kind) = insert_kind
        {
            if !insert_keys
                .iter()
                .any(|k| *k == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE))
            {
                insert_keys.push(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
            }
            self.last_change = Some(match kind {
                ActiveInsertKind::Normal { pos, count } => RepeatableEdit::InsertSession {
                    pos,
                    count,
                    keys: insert_keys,
                },
                ActiveInsertKind::ChangeTarget {
                    register,
                    count,
                    target,
                } => RepeatableEdit::ChangeTarget {
                    register,
                    count,
                    target,
                    keys: insert_keys,
                },
                ActiveInsertKind::SubstituteChars { register, count } => {
                    RepeatableEdit::SubstituteChars {
                        register,
                        count,
                        keys: insert_keys,
                    }
                }
                ActiveInsertKind::SubstituteLines { register, count } => {
                    RepeatableEdit::SubstituteLines {
                        register,
                        count,
                        keys: insert_keys,
                    }
                }
                ActiveInsertKind::VisualChange {
                    kind: vkind,
                    row_span,
                    col_span,
                } => RepeatableEdit::VisualEdit {
                    kind: vkind,
                    row_span,
                    col_span,
                    op: VisualRepeatOp::Change { keys: insert_keys },
                },
                ActiveInsertKind::BlockInsert(_) => unreachable!(),
            });
        }

        let (row, cur_char_col) = cursor_row_char_col(editor);
        let lg = LineGraphemes::for_line(editor.active_buffer(), row);
        let g_col = lg.char_col_to_grapheme(cur_char_col);
        let new_g = g_col.saturating_sub(1).min(lg.max_normal_grapheme());
        let new_char_col = lg.grapheme_to_char_col(new_g, false);
        set_cursor_row_char_col(editor, row, new_char_col);
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }

    pub(crate) fn enter_insert_newline_step(
        &mut self,
        editor: &mut EditorState,
        gid: Option<UndoGroupId>,
    ) -> Result<(), ModalError> {
        let (row, _) = cursor_row_char_col(editor);
        if self.pending_autoindent_row == Some(row)
            && is_line_all_vim_blank(editor.active_buffer(), row)
        {
            let buf = editor.active_buffer();
            let line_start_char = buf.rope().line_to_char(row);
            let content_chars = line_content_char_len(buf, row);
            if content_chars > 0 {
                let sb = buf.rope().char_to_byte(line_start_char);
                let eb = buf.rope().char_to_byte(line_start_char + content_chars);
                let cs = ChangeSet::single(Edit::new(ByteIdx(sb), ByteIdx(eb), ""), buf.rope())?;
                let tx = Transaction::new(
                    cs,
                    Some(editor.cursor()),
                    Some(CharIdx(line_start_char)),
                    gid,
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
            }
        }
        let orig_cursor = editor.cursor();
        let (cur_row, _) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let indent = leading_indent_string(buf, cur_row);
        let line_start_char = buf.rope().line_to_char(cur_row);
        let content_chars = line_content_char_len(buf, cur_row);
        let ins_char = line_start_char + content_chars;
        let ins_byte = buf.rope().char_to_byte(ins_char);
        let insertion = format!("\n{indent}");
        let new_cursor = CharIdx(ins_char + 1 + indent.chars().count());
        let cs = ChangeSet::single(
            Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), insertion),
            buf.rope(),
        )?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(new_cursor),
            gid,
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.pending_autoindent_row = if indent.is_empty() {
            None
        } else {
            Some(cur_row + 1)
        };
        self.indent_new_line(cur_row + 1, editor)
    }

    pub(crate) fn finish_block_insert(
        &mut self,
        editor: &mut EditorState,
        session: &BlockInsertSession,
        fallback_text: &str,
        gid: Option<UndoGroupId>,
    ) -> Result<(), ModalError> {
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let tabstop = editor.active_window().options.tabstop;
        let min_row_content = line_content_char_len(buf, session.min_row);
        let min_row_cur_col = cursor_row_char_col(editor).1;
        let inserted = if min_row_cur_col >= session.anchor_char_on_min_row
            && min_row_cur_col <= min_row_content
        {
            let start_c = rope.line_to_char(session.min_row) + session.anchor_char_on_min_row;
            let end_c = rope.line_to_char(session.min_row) + min_row_cur_col;
            rope.slice(start_c..end_c).to_string()
        } else {
            fallback_text.to_owned()
        };

        if !inserted.is_empty() && session.max_row > session.min_row {
            let mut edits = Vec::new();
            for r in (session.min_row + 1)..=session.max_row.min(buf.len_lines().saturating_sub(1))
            {
                let lg = LineGraphemes::for_line(buf, r);
                let line_w = lg.total_display_width(tabstop);
                if session.after {
                    if session.want_eol {
                        let eol_char = rope.line_to_char(r) + line_content_char_len(buf, r);
                        let eol_byte = rope.char_to_byte(eol_char);
                        edits.push(Edit::new(
                            ByteIdx(eol_byte),
                            ByteIdx(eol_byte),
                            inserted.clone(),
                        ));
                    } else {
                        let target_dcol = session.max_dcol + 1;
                        if line_w < target_dcol {
                            let eol_char = rope.line_to_char(r) + line_content_char_len(buf, r);
                            let eol_byte = rope.char_to_byte(eol_char);
                            let pad = " ".repeat(target_dcol - line_w);
                            edits.push(Edit::new(
                                ByteIdx(eol_byte),
                                ByteIdx(eol_byte),
                                format!("{pad}{inserted}"),
                            ));
                        } else {
                            let col = display_col_to_insert_char_col(&lg, target_dcol, tabstop);
                            let ins_byte = rope.char_to_byte(rope.line_to_char(r) + col);
                            edits.push(Edit::new(
                                ByteIdx(ins_byte),
                                ByteIdx(ins_byte),
                                inserted.clone(),
                            ));
                        }
                    }
                } else {
                    if line_w < session.min_dcol {
                        continue;
                    }
                    let col = display_col_to_insert_char_col(&lg, session.min_dcol, tabstop);
                    let ins_byte = rope.char_to_byte(rope.line_to_char(r) + col);
                    edits.push(Edit::new(
                        ByteIdx(ins_byte),
                        ByteIdx(ins_byte),
                        inserted.clone(),
                    ));
                }
            }
            if !edits.is_empty() {
                let orig_cur = editor.cursor();
                let cs = ChangeSet::from_edits(edits, rope)?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cur),
                    Some(orig_cur),
                    gid,
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
            }
        }

        if session.is_change {
            let min_lg = LineGraphemes::for_line(editor.active_buffer(), session.min_row);
            let cur_col = if inserted.is_empty() {
                let g = min_lg.display_col_to_grapheme(session.min_dcol, tabstop);
                min_lg.grapheme_to_char_col(g, false)
            } else {
                let end_col = session.anchor_char_on_min_row + inserted.chars().count();
                let g = min_lg
                    .char_col_to_grapheme(end_col)
                    .saturating_sub(1)
                    .min(min_lg.max_normal_grapheme());
                min_lg.grapheme_to_char_col(g, false)
            };
            set_cursor_row_char_col(editor, session.min_row, cur_col);
            clamp_cursor_to_normal_grapheme(editor);
        } else {
            // Cursor lands on `min_row` at `min_dcol` (top-left of block, matching Vim)
            let min_lg = LineGraphemes::for_line(editor.active_buffer(), session.min_row);
            let g = min_lg.display_col_to_grapheme(session.min_dcol, tabstop);
            let target_col = min_lg.grapheme_to_char_col(g, false);
            set_cursor_row_char_col(editor, session.min_row, target_col);
            clamp_cursor_to_normal_grapheme(editor);
        }
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }

    pub(crate) fn ensure_insert_undo_group(&mut self, editor: &mut EditorState) -> UndoGroupId {
        if let Some(gid) = self.insert_undo_group {
            gid
        } else {
            let gid = editor.next_active_undo_group_id();
            self.insert_undo_group = Some(gid);
            gid
        }
    }

    pub(crate) fn insert_text(
        &mut self,
        text: &str,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        self.replace_before_cursor(0, text, editor)
    }

    pub(crate) fn insert_backspace(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let clamped = editor.cursor().0.min(editor.active_buffer().text_end().0);
        if clamped == 0 {
            self.pending_autoindent_row = None;
            return Ok(());
        }
        let gid = self.ensure_insert_undo_group(editor);
        let (row, cur_char_col) = cursor_row_char_col(editor);

        let (start_byte, end_byte, new_cursor_char, clears_ai) = {
            let buf = editor.active_buffer();
            let rope = buf.rope();
            if cur_char_col == 0 {
                let prev_row = row - 1;
                let prev_start_char = rope.line_to_char(prev_row);
                let prev_content_chars = line_content_char_len(buf, prev_row);
                let nl_start_char = prev_start_char + prev_content_chars;
                (
                    rope.char_to_byte(nl_start_char),
                    rope.char_to_byte(clamped),
                    nl_start_char,
                    true,
                )
            } else {
                let lg = LineGraphemes::for_line(buf, row);
                let line_start_char = rope.line_to_char(row);
                let line_start_byte = rope.line_to_byte(row);
                let g_idx = lg.char_col_to_grapheme(cur_char_col);
                let (del_start_b, del_end_b, target_char_col) =
                    if g_idx < lg.len() && cur_char_col > lg.grapheme_char_start(g_idx) {
                        let (bs, be) = lg.grapheme_byte_range(g_idx);
                        (bs, be, lg.grapheme_char_start(g_idx))
                    } else if g_idx > 0 {
                        let (bs, be) = lg.grapheme_byte_range(g_idx - 1);
                        (bs, be, lg.grapheme_char_start(g_idx - 1))
                    } else {
                        (0, 0, 0)
                    };
                (
                    line_start_byte + del_start_b,
                    line_start_byte + del_end_b,
                    line_start_char + target_char_col,
                    target_char_col == 0,
                )
            }
        };

        if clears_ai || self.pending_autoindent_row != Some(row) {
            self.pending_autoindent_row = None;
        }

        if start_byte == end_byte {
            return Ok(());
        }

        let rope = editor.active_buffer().rope();
        let cs = ChangeSet::single(Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""), rope)?;
        let tx = Transaction::new(
            cs,
            Some(CharIdx(clamped)),
            Some(CharIdx(new_cursor_char)),
            Some(gid),
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.motion_state.curswant = None;
        Ok(())
    }

    pub(crate) fn insert_newline(&mut self, editor: &mut EditorState) -> Result<(), ModalError> {
        let gid = self.ensure_insert_undo_group(editor);
        let (row, col) = cursor_row_char_col(editor);
        let strip_prev_ai = self.pending_autoindent_row == Some(row)
            && is_line_all_vim_blank(editor.active_buffer(), row);

        let buf = editor.active_buffer();
        let rope = buf.rope();
        let line_start_char = rope.line_to_char(row);
        let content_len = line_content_char_len(buf, row);
        let clamped_col = col.min(content_len);
        let cursor_char = line_start_char + clamped_col;
        let cursor_byte = rope.char_to_byte(cursor_char);

        let indent = leading_indent_string(buf, row);
        let indent_chars = indent.chars().count();

        let (start_byte, end_byte, replacement, new_cursor_char, next_ai_row) = if strip_prev_ai {
            let line_start_byte = rope.line_to_byte(row);
            let line_end_byte = rope.char_to_byte(line_start_char + content_len);
            let rep = format!("\n{indent}");
            let new_cur = line_start_char + 1 + indent_chars;
            let ai_next = if indent.is_empty() {
                None
            } else {
                Some(row + 1)
            };
            (line_start_byte, line_end_byte, rep, new_cur, ai_next)
        } else if clamped_col >= indent_chars {
            let rep = format!("\n{indent}");
            let has_trailing_non_blank = !rope
                .line(row)
                .chars()
                .take(content_len)
                .skip(clamped_col)
                .all(motions::is_vim_blank);
            let ai_next = if indent.is_empty() || has_trailing_non_blank {
                None
            } else {
                Some(row + 1)
            };
            (
                cursor_byte,
                cursor_byte,
                rep,
                cursor_char + 1 + indent_chars,
                ai_next,
            )
        } else {
            let prefix: String = indent.chars().take(clamped_col).collect();
            let end_char = line_start_char + indent_chars;
            let end_b = rope.char_to_byte(end_char);
            let rep = format!("\n{prefix}");
            let has_trailing_non_blank = !rope
                .line(row)
                .chars()
                .take(content_len)
                .skip(indent_chars)
                .all(motions::is_vim_blank);
            let ai_next = if prefix.is_empty() || has_trailing_non_blank {
                None
            } else {
                Some(row + 1)
            };
            (
                cursor_byte,
                end_b,
                rep,
                cursor_char + 1 + clamped_col,
                ai_next,
            )
        };

        let cs = ChangeSet::single(
            Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), replacement),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(CharIdx(cursor_char)),
            Some(CharIdx(new_cursor_char)),
            Some(gid),
            TxOrigin::InsertGroup,
        );
        editor.commit_active(tx)?;
        self.pending_autoindent_row = next_ai_row;
        self.motion_state.curswant = None;
        self.indent_new_line(row + 1, editor)
    }

    pub(crate) fn delete_chars_under_cursor(
        &mut self,
        editor: &mut EditorState,
        count: usize,
    ) -> Result<(), ModalError> {
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let lg = LineGraphemes::for_line(buf, row);
        if lg.is_empty() {
            return Ok(());
        }

        let g_col = lg.char_col_to_grapheme(cur_char_col);
        if g_col >= lg.len() {
            return Ok(());
        }

        let del_count = count.min(lg.len() - g_col);
        let rope = buf.rope();
        let line_start_byte = rope.line_to_byte(row);
        let line_start_char = rope.line_to_char(row);

        let (start_b, _) = lg.grapheme_byte_range(g_col);
        let (_, end_b) = lg.grapheme_byte_range(g_col + del_count - 1);
        let start_byte = line_start_byte + start_b;
        let end_byte = line_start_byte + end_b;
        let start_char = line_start_char + lg.grapheme_char_start(g_col);
        let deleted_text = lg.line_text[start_b..end_b].to_owned();

        let remaining = lg.len() - del_count;
        let new_g = if remaining == 0 {
            0
        } else {
            g_col.min(remaining - 1)
        };
        let new_char_col = if remaining == 0 {
            0
        } else if new_g < g_col {
            lg.grapheme_char_start(new_g)
        } else {
            lg.grapheme_char_start(g_col)
        };
        let new_cursor = CharIdx(line_start_char + new_char_col);

        let cs = ChangeSet::single(Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""), rope)?;
        let tx = Transaction::new(
            cs,
            Some(CharIdx(start_char)),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        editor.delete_to_register(
            None,
            RegisterEntry {
                text: deleted_text,
                kind: RegisterKind::Charwise,
                block_width: None,
            },
            false,
        );
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }

    pub(crate) fn delete_chars_before_cursor(
        &mut self,
        editor: &mut EditorState,
        count: usize,
    ) -> Result<(), ModalError> {
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let lg = LineGraphemes::for_line(buf, row);
        if lg.is_empty() {
            return Ok(());
        }
        let g_col = lg.char_col_to_grapheme(cur_char_col);
        if g_col == 0 {
            return Ok(());
        }
        let del_count = count.min(g_col);
        let start_g = g_col - del_count;
        let rope = buf.rope();
        let line_start_byte = rope.line_to_byte(row);
        let line_start_char = rope.line_to_char(row);
        let (sb, _) = lg.grapheme_byte_range(start_g);
        let (_, eb) = lg.grapheme_byte_range(g_col - 1);
        let deleted = lg.line_text[sb..eb].to_owned();
        let new_cursor = CharIdx(line_start_char + lg.grapheme_char_start(start_g));

        let cs = ChangeSet::single(
            Edit::new(
                ByteIdx(line_start_byte + sb),
                ByteIdx(line_start_byte + eb),
                "",
            ),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(editor.cursor()),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        editor.delete_to_register(
            None,
            RegisterEntry {
                text: deleted,
                kind: RegisterKind::Charwise,
                block_width: None,
            },
            false,
        );
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }
}
