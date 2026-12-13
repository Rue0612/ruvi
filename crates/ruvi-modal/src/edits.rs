//! Single-command edits: `s`/`S`, `r`, paste, `>`/`<`, `J` and case toggles.

use super::*;

impl ModalEngine {
    pub(crate) fn execute_substitute_chars(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        count: usize,
    ) -> Result<(), ModalError> {
        let gid = editor.next_active_undo_group_id();
        let orig_cursor = editor.cursor();
        let (row, cur_char_col) = cursor_row_char_col(editor);
        let buf = editor.active_buffer();
        let lg = LineGraphemes::for_line(buf, row);
        if !lg.is_empty() {
            let g_col = lg.char_col_to_grapheme(cur_char_col);
            if g_col < lg.len() {
                let del_count = count.min(lg.len() - g_col);
                let rope = buf.rope();
                let line_start_byte = rope.line_to_byte(row);
                let line_start_char = rope.line_to_char(row);
                let (sb, _) = lg.grapheme_byte_range(g_col);
                let (_, eb) = lg.grapheme_byte_range(g_col + del_count - 1);
                let start_byte = line_start_byte + sb;
                let end_byte = line_start_byte + eb;
                let s_char = line_start_char + lg.grapheme_char_start(g_col);
                let e_char = line_start_char + lg.grapheme_char_end(g_col + del_count - 1);
                let deleted = rope.slice(s_char..e_char).to_string();
                let cs =
                    ChangeSet::single(Edit::new(ByteIdx(start_byte), ByteIdx(end_byte), ""), rope)?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(CharIdx(s_char)),
                    Some(gid),
                    TxOrigin::InsertGroup,
                );
                editor.commit_active(tx)?;
                editor.delete_to_register(
                    register,
                    RegisterEntry {
                        text: deleted,
                        kind: RegisterKind::Charwise,
                        block_width: None,
                    },
                    false,
                );
            }
        }
        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.motion_state.curswant = None;
        if !self.replaying_dot {
            self.active_insert_keys.clear();
            self.active_insert_text.clear();
            self.active_insert_kind = Some(ActiveInsertKind::SubstituteChars { register, count });
        }
        Ok(())
    }

    pub(crate) fn execute_substitute_lines(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        count: usize,
    ) -> Result<(), ModalError> {
        let (row, _) = cursor_row_char_col(editor);
        let range = linewise_range(
            editor.active_buffer(),
            row,
            row.saturating_add(count.saturating_sub(1)),
        );
        self.change_resolved_range(editor, register, range, OperatorTarget::Linewise, count)?;
        if !self.replaying_dot {
            self.active_insert_kind = Some(ActiveInsertKind::SubstituteLines { register, count });
        }
        Ok(())
    }

    pub(crate) fn execute_replace_char(
        &mut self,
        editor: &mut EditorState,
        ch: char,
        count: usize,
    ) -> Result<(), ModalError> {
        if let Mode::Visual(vkind) = self.mode {
            let Some(vis) = self.visual.take() else {
                return Ok(());
            };
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
            self.mode = Mode::Normal;
            if vkind == VisualKind::Block {
                let tabstop = editor.active_window().options.tabstop;
                let geom = compute_block_geometry(
                    editor.active_buffer(),
                    vis.anchor,
                    cur,
                    vis.block_want_eol,
                    tabstop,
                );
                self.replace_block(editor, &geom, ch, tabstop)?;
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::VisualEdit {
                        kind: VisualKind::Block,
                        row_span: geom.max_row.saturating_sub(geom.min_row),
                        col_span: geom.max_dcol.saturating_sub(geom.min_dcol) + 1,
                        op: VisualRepeatOp::ReplaceChar(ch),
                    });
                }
                return Ok(());
            }
            let range = visual_linear_range(editor.active_buffer(), vkind, vis.anchor, cur);
            self.replace_linear_range(editor, range, ch)?;
            if !self.replaying_dot {
                self.last_change = Some(RepeatableEdit::VisualEdit {
                    kind: vkind,
                    row_span: range.end_row.saturating_sub(range.start_row),
                    col_span: range.end.0.saturating_sub(range.start.0),
                    op: VisualRepeatOp::ReplaceChar(ch),
                });
            }
            return Ok(());
        }

        let (row, char_col) = cursor_row_char_col(editor);
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let lg = LineGraphemes::for_line(buf, row);
        if lg.is_empty() {
            return Ok(());
        }
        let g = lg.char_col_to_grapheme(char_col);
        if g + count > lg.len() {
            return Ok(());
        }
        let rope = buf.rope();
        let line_start_byte = rope.line_to_byte(row);
        let line_start_char = rope.line_to_char(row);
        let (sb, _) = lg.grapheme_byte_range(g);
        let (_, eb) = lg.grapheme_byte_range(g + count - 1);

        let replacement = if ch == '\n' {
            "\n".to_owned()
        } else {
            let mut s = String::with_capacity(ch.len_utf8() * count);
            for _ in 0..count {
                s.push(ch);
            }
            s
        };
        let new_cursor = if ch == '\n' {
            CharIdx(line_start_char + lg.grapheme_char_start(g) + 1)
        } else {
            CharIdx(line_start_char + lg.grapheme_char_start(g) + (count - 1))
        };
        let cs = ChangeSet::single(
            Edit::new(
                ByteIdx(line_start_byte + sb),
                ByteIdx(line_start_byte + eb),
                replacement,
            ),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        clamp_cursor_to_normal_grapheme(editor);
        if !self.replaying_dot {
            self.last_change = Some(RepeatableEdit::ReplaceChar { ch, count });
        }
        Ok(())
    }

    pub(crate) fn replace_linear_range(
        &self,
        editor: &mut EditorState,
        range: ResolvedRange,
        ch: char,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let s = range.start.0.min(rope.len_chars());
        let e = range.end.0.min(rope.len_chars());
        if s >= e {
            return Ok(());
        }
        let mut edits = Vec::new();
        for row in range.start_row..=range.end_row {
            let lg = LineGraphemes::for_line(buf, row);
            if lg.is_empty() {
                continue;
            }
            let line_start_char = rope.line_to_char(row);
            let line_start_byte = rope.line_to_byte(row);
            for g in 0..lg.len() {
                let gs_char = line_start_char + lg.grapheme_char_start(g);
                let ge_char = line_start_char + lg.grapheme_char_end(g);
                if ge_char > s && gs_char < e {
                    let (bs, be) = lg.grapheme_byte_range(g);
                    edits.push(Edit::new(
                        ByteIdx(line_start_byte + bs),
                        ByteIdx(line_start_byte + be),
                        ch.to_string(),
                    ));
                }
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let cs = ChangeSet::from_edits(edits, rope)?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(CharIdx(s)),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        clamp_cursor_to_normal_grapheme(editor);
        Ok(())
    }

    pub(crate) fn replace_block(
        &mut self,
        editor: &mut EditorState,
        geom: &BlockGeometry,
        ch: char,
        tabstop: u8,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let rep_w = char_display_width(ch).max(1);
        let mut edits = Vec::new();
        for row in geom.min_row..=geom.max_row {
            let lg = LineGraphemes::for_line(buf, row);
            if lg.is_empty() {
                continue;
            }
            let line_start_byte = rope.line_to_byte(row);
            let mut sb: Option<usize> = None;
            let mut eb: usize = 0;
            let mut span_dstart: usize = 0;
            let mut span_dend: usize = 0;
            for g in 0..lg.len() {
                let (dstart, dend) = lg.grapheme_display_bounds(g, tabstop);
                if dend > dstart && dstart <= geom.max_dcol && dend > geom.min_dcol {
                    let (bs, be) = lg.grapheme_byte_range(g);
                    if sb.is_none() {
                        sb = Some(bs);
                        span_dstart = dstart;
                    }
                    eb = be;
                    span_dend = dend;
                }
            }
            if let Some(start_b) = sb {
                let span_w = span_dend.saturating_sub(span_dstart);
                let copies = span_w / rep_w;
                let rem = span_w % rep_w;
                let mut rep_str = String::with_capacity(copies * ch.len_utf8() + rem);
                for _ in 0..copies {
                    rep_str.push(ch);
                }
                for _ in 0..rem {
                    rep_str.push(' ');
                }
                edits.push(Edit::new(
                    ByteIdx(line_start_byte + start_b),
                    ByteIdx(line_start_byte + eb),
                    rep_str,
                ));
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let cs = ChangeSet::from_edits(edits, rope)?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(orig_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
        let g = lg.display_col_to_grapheme(geom.min_dcol, tabstop);
        let c = lg.grapheme_to_char_col(g, false);
        set_cursor_row_char_col(editor, geom.min_row, c);
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }

    pub(crate) fn delete_block(
        &mut self,
        editor: &mut EditorState,
        geom: &BlockGeometry,
        tabstop: u8,
        undo_group: Option<UndoGroupId>,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let mut edits = Vec::new();
        for row in geom.min_row..=geom.max_row {
            let lg = LineGraphemes::for_line(buf, row);
            if let Some((sb, eb)) = block_row_byte_span(&lg, geom.min_dcol, geom.max_dcol, tabstop)
            {
                let line_start_byte = rope.line_to_byte(row);
                edits.push(Edit::new(
                    ByteIdx(line_start_byte + sb),
                    ByteIdx(line_start_byte + eb),
                    "",
                ));
            }
        }
        let origin = if undo_group.is_some() {
            TxOrigin::InsertGroup
        } else {
            TxOrigin::User
        };
        if !edits.is_empty() {
            let cs = ChangeSet::from_edits(edits, rope)?;
            let tx = Transaction::new(cs, Some(orig_cursor), Some(orig_cursor), undo_group, origin);
            editor.commit_active(tx)?;
        }
        let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
        if undo_group.is_some() {
            let col = display_col_to_insert_char_col(&lg, geom.min_dcol, tabstop);
            let target = CharIdx(editor.active_buffer().rope().line_to_char(geom.min_row) + col);
            editor.set_cursor(target);
        } else {
            let g = lg.display_col_to_grapheme(geom.min_dcol, tabstop);
            let col = lg.grapheme_to_char_col(g, false);
            set_cursor_row_char_col(editor, geom.min_row, col);
        }
        self.motion_state.curswant = Some(current_display_col(editor));
        Ok(())
    }

    pub(crate) fn execute_paste(
        &mut self,
        editor: &mut EditorState,
        register: Option<RegisterName>,
        after: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        let reg_name = register.unwrap_or(RegisterName::Unnamed);
        let entry = editor.read_register_with(
            reg_name,
            self.last_search.as_deref(),
            self.last_ex.as_deref(),
            self.last_inserted.as_deref(),
        );
        let Some(entry) = entry else {
            if self.mode.is_visual() {
                self.finish_visual_to_normal(editor);
            }
            return Ok(());
        };

        // Visual-mode paste replaces selection with register contents (saving replaced text to "")
        if let Mode::Visual(vkind) = self.mode {
            let Some(vis) = self.visual.take() else {
                return Ok(());
            };
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
            self.mode = Mode::Normal;
            if vkind == VisualKind::Block {
                let tabstop = editor.active_window().options.tabstop;
                let geom = compute_block_geometry(
                    editor.active_buffer(),
                    vis.anchor,
                    cur,
                    vis.block_want_eol,
                    tabstop,
                );
                let deleted = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                self.delete_block(editor, &geom, tabstop, None)?;
                editor.delete_to_register(None, deleted, geom.min_row < geom.max_row);
                self.paste_entry(editor, &entry, false, count)?;
            } else {
                let old_total_lines = editor.active_buffer().len_lines().max(1);
                let range = visual_linear_range(editor.active_buffer(), vkind, vis.anchor, cur);
                self.delete_resolved_range(editor, None, range)?;
                if vkind == VisualKind::Line && entry.kind == RegisterKind::Linewise {
                    let deleted_all = range.start_row == 0 && range.end_row + 1 >= old_total_lines;
                    let deleted_at_eof =
                        range.end_row + 1 >= old_total_lines && range.start_row > 0;
                    if deleted_all {
                        let single_line = entry.text.strip_suffix('\n').unwrap_or(&entry.text);
                        let mut repeated = String::new();
                        for i in 0..count {
                            if i > 0 {
                                repeated.push('\n');
                            }
                            repeated.push_str(single_line);
                        }
                        let orig_cur = editor.cursor();
                        let len_bytes = editor.active_buffer().len_bytes();
                        let cs = ChangeSet::single(
                            Edit::new(ByteIdx(0), ByteIdx(len_bytes), repeated),
                            editor.active_buffer().rope(),
                        )?;
                        let tx = Transaction::new(
                            cs,
                            Some(orig_cur),
                            Some(CharIdx(0)),
                            None,
                            TxOrigin::User,
                        );
                        editor.commit_active(tx)?;
                        let lg = LineGraphemes::for_line(editor.active_buffer(), 0);
                        let g = lg.first_non_blank_normal_grapheme();
                        let c = lg.grapheme_to_char_col(g, false);
                        set_cursor_row_char_col(editor, 0, c);
                    } else {
                        self.paste_entry(editor, &entry, deleted_at_eof, count)?;
                    }
                } else {
                    self.paste_entry(editor, &entry, false, count)?;
                }
            }
            return Ok(());
        }

        self.paste_entry(editor, &entry, after, count)?;
        if !self.replaying_dot {
            self.last_change = Some(RepeatableEdit::Paste {
                register,
                after,
                count,
            });
        }
        Ok(())
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn paste_entry(
        &self,
        editor: &mut EditorState,
        entry: &RegisterEntry,
        after: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        if entry.text.is_empty() && entry.kind != RegisterKind::Blockwise {
            return Ok(());
        }
        let orig_cursor = editor.cursor();
        let (row, char_col) = cursor_row_char_col(editor);

        match entry.kind {
            RegisterKind::Charwise => {
                let repeated = entry.text.repeat(count);
                let repeated_chars = repeated.chars().count();
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let lg = LineGraphemes::for_line(buf, row);
                let ins_col = if lg.is_empty() {
                    0
                } else if after {
                    let g = lg
                        .char_col_to_grapheme(char_col)
                        .min(lg.max_normal_grapheme());
                    lg.grapheme_char_end(g)
                } else {
                    let g = lg
                        .char_col_to_grapheme(char_col)
                        .min(lg.max_normal_grapheme());
                    lg.grapheme_char_start(g)
                };
                let ins_char = rope.line_to_char(row) + ins_col;
                let ins_byte = rope.char_to_byte(ins_char);
                let new_cursor = CharIdx(ins_char + repeated_chars.saturating_sub(1));
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), repeated),
                    rope,
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(new_cursor),
                    None,
                    TxOrigin::User,
                );
                editor.commit_active(tx)?;
                clamp_cursor_to_normal_grapheme(editor);
            }
            RegisterKind::Linewise => {
                let single_line = entry.text.strip_suffix('\n').unwrap_or(&entry.text);
                let mut repeated = String::new();
                for i in 0..count {
                    if i > 0 {
                        repeated.push('\n');
                    }
                    repeated.push_str(single_line);
                }
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let (ins_byte, payload, target_row) = if after {
                    let line_end_char = rope.line_to_char(row) + line_content_char_len(buf, row);
                    let b = rope.char_to_byte(line_end_char);
                    (b, format!("\n{repeated}"), row + 1)
                } else {
                    let b = rope.line_to_byte(row);
                    (b, format!("{repeated}\n"), row)
                };
                let cs = ChangeSet::single(
                    Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), payload),
                    rope,
                )?;
                let tx = Transaction::new(
                    cs,
                    Some(orig_cursor),
                    Some(CharIdx(0)),
                    None,
                    TxOrigin::User,
                );
                editor.commit_active(tx)?;
                let lg = LineGraphemes::for_line(editor.active_buffer(), target_row);
                let g = lg.first_non_blank_normal_grapheme();
                let c = lg.grapheme_to_char_col(g, false);
                set_cursor_row_char_col(editor, target_row, c);
            }
            RegisterKind::Blockwise => {
                let tabstop = editor.active_window().options.tabstop;
                let lines: Vec<&str> = entry.text.split('\n').collect();
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let lg0 = LineGraphemes::for_line(buf, row);
                let target_dcol = if lg0.is_empty() {
                    0
                } else {
                    let g = lg0
                        .char_col_to_grapheme(char_col)
                        .min(lg0.max_normal_grapheme());
                    let (ds, de) = lg0.grapheme_display_bounds(g, tabstop);
                    if after { de } else { ds }
                };

                let total_lines = buf.len_lines().max(1);
                let mut edits = Vec::new();
                let mut eof_append = String::new();

                for (i, piece) in lines.iter().enumerate() {
                    let seg = piece.repeat(count);
                    let r = row + i;
                    if r < total_lines {
                        let r_lg = LineGraphemes::for_line(buf, r);
                        let line_w = r_lg.total_display_width(tabstop);
                        if line_w < target_dcol {
                            let content_end_byte = rope
                                .char_to_byte(rope.line_to_char(r) + line_content_char_len(buf, r));
                            let pad = " ".repeat(target_dcol - line_w);
                            edits.push(Edit::new(
                                ByteIdx(content_end_byte),
                                ByteIdx(content_end_byte),
                                format!("{pad}{seg}"),
                            ));
                        } else {
                            let ins_col =
                                display_col_to_insert_char_col(&r_lg, target_dcol, tabstop);
                            let ins_byte = rope.char_to_byte(rope.line_to_char(r) + ins_col);
                            edits.push(Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), seg));
                        }
                    } else {
                        eof_append.push('\n');
                        for _ in 0..target_dcol {
                            eof_append.push(' ');
                        }
                        eof_append.push_str(&seg);
                    }
                }
                if !eof_append.is_empty() {
                    let eof_b = rope.len_bytes();
                    edits.push(Edit::new(ByteIdx(eof_b), ByteIdx(eof_b), eof_append));
                }
                if !edits.is_empty() {
                    let cs = ChangeSet::from_edits(edits, rope)?;
                    let tx = Transaction::new(
                        cs,
                        Some(orig_cursor),
                        Some(orig_cursor),
                        None,
                        TxOrigin::User,
                    );
                    editor.commit_active(tx)?;
                }
                let final_lg = LineGraphemes::for_line(editor.active_buffer(), row);
                let g = final_lg.display_col_to_grapheme(target_dcol, tabstop);
                let col = final_lg.grapheme_to_char_col(g, false);
                set_cursor_row_char_col(editor, row, col);
            }
        }
        Ok(())
    }

    pub(crate) fn shift_lines(
        &self,
        editor: &mut EditorState,
        start_row: usize,
        end_row: usize,
        indent: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let tabstop = usize::from(editor.active_window().options.tabstop.max(1));
        let shift_width = tabstop * count.max(1);
        let mut edits = Vec::new();
        for r in start_row..=end_row.min(buf.len_lines().saturating_sub(1)) {
            let line_start_byte = rope.line_to_byte(r);
            let content_len = line_content_char_len(buf, r);
            if content_len == 0 {
                continue;
            }
            if indent {
                let pad = "\t".repeat(count.max(1));
                edits.push(Edit::new(
                    ByteIdx(line_start_byte),
                    ByteIdx(line_start_byte),
                    pad,
                ));
            } else {
                let line_str: String = rope.line(r).chars().take(content_len).collect();
                let mut remove_bytes = 0usize;
                let mut removed_cols = 0usize;
                for ch in line_str.chars() {
                    if removed_cols >= shift_width {
                        break;
                    }
                    if ch == ' ' {
                        remove_bytes += 1;
                        removed_cols += 1;
                    } else if ch == '\t' {
                        remove_bytes += 1;
                        removed_cols += tabstop - (removed_cols % tabstop);
                    } else {
                        break;
                    }
                }
                if remove_bytes > 0 {
                    edits.push(Edit::new(
                        ByteIdx(line_start_byte),
                        ByteIdx(line_start_byte + remove_bytes),
                        "",
                    ));
                }
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let cs = ChangeSet::from_edits(edits, rope)?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(orig_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        let lg = LineGraphemes::for_line(editor.active_buffer(), start_row);
        let g = lg.first_non_blank_normal_grapheme();
        let c = lg.grapheme_to_char_col(g, false);
        set_cursor_row_char_col(editor, start_row, c);
        Ok(())
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn execute_join_lines(
        &mut self,
        editor: &mut EditorState,
        count: usize,
        preserve_spaces: bool,
    ) -> Result<(), ModalError> {
        let (start_row, end_row, is_visual) = if let Mode::Visual(vkind) = self.mode {
            let Some(vis) = self.visual.take() else {
                return Ok(());
            };
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
            self.mode = Mode::Normal;
            let range = visual_linear_range(editor.active_buffer(), vkind, vis.anchor, cur);
            let end_r = if range.start_row == range.end_row {
                (range.start_row + 1).min(editor.active_buffer().len_lines().saturating_sub(1))
            } else {
                range.end_row
            };
            (range.start_row, end_r, true)
        } else {
            let (r, _) = cursor_row_char_col(editor);
            let total = editor.active_buffer().len_lines().max(1);
            let lines_to_join = count.max(2);
            let end_r = (r + lines_to_join - 1).min(total - 1);
            (r, end_r, false)
        };

        if end_row <= start_row {
            return Ok(());
        }

        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let rope = buf.rope();
        let mut edits = Vec::new();
        let start_content_len = line_content_char_len(buf, start_row);
        let mut joined_len = start_content_len;
        let mut accumulated_last_char = if start_content_len > 0 {
            Some(rope.char(rope.line_to_char(start_row) + start_content_len - 1))
        } else {
            None
        };
        let mut final_join_col_chars = start_content_len;

        for r in start_row..end_row {
            let line_start_char = rope.line_to_char(r);
            let content_len = line_content_char_len(buf, r);
            let eol_char = line_start_char + content_len;
            let eol_byte = rope.char_to_byte(eol_char);

            let next_start_char = rope.line_to_char(r + 1);
            let next_content_len = line_content_char_len(buf, r + 1);
            let leading_ws_chars = if preserve_spaces {
                0
            } else {
                rope.line(r + 1)
                    .chars()
                    .take(next_content_len)
                    .take_while(|&c| c == ' ' || c == '\t')
                    .count()
            };
            let next_nonblank_byte = rope.char_to_byte(next_start_char + leading_ws_chars);
            let trimmed_next_len = next_content_len.saturating_sub(leading_ws_chars);

            let sep = if preserve_spaces
                || trimmed_next_len == 0
                || matches!(accumulated_last_char, None | Some(' ' | '\t'))
            {
                ""
            } else {
                " "
            };

            if r + 1 == end_row {
                final_join_col_chars = joined_len;
            }
            joined_len += sep.chars().count() + trimmed_next_len;
            if trimmed_next_len > 0 {
                accumulated_last_char = Some(rope.char(next_start_char + next_content_len - 1));
            }
            edits.push(Edit::new(
                ByteIdx(eol_byte),
                ByteIdx(next_nonblank_byte),
                sep,
            ));
        }

        let new_cursor = CharIdx(rope.line_to_char(start_row) + final_join_col_chars);
        let cs = ChangeSet::from_edits(edits, rope)?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        clamp_cursor_to_normal_grapheme(editor);
        if !self.replaying_dot {
            if is_visual {
                self.last_change = Some(RepeatableEdit::VisualEdit {
                    kind: VisualKind::Line,
                    row_span: end_row.saturating_sub(start_row),
                    col_span: 0,
                    op: VisualRepeatOp::Join { preserve_spaces },
                });
            } else {
                self.last_change = Some(RepeatableEdit::JoinLines {
                    count,
                    preserve_spaces,
                });
            }
        }
        Ok(())
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn execute_toggle_case(
        &mut self,
        editor: &mut EditorState,
        count: usize,
    ) -> Result<(), ModalError> {
        if let Mode::Visual(vkind) = self.mode {
            let Some(vis) = self.visual.take() else {
                return Ok(());
            };
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
            self.mode = Mode::Normal;
            if vkind == VisualKind::Block {
                let tabstop = editor.active_window().options.tabstop;
                let geom = compute_block_geometry(
                    editor.active_buffer(),
                    vis.anchor,
                    cur,
                    vis.block_want_eol,
                    tabstop,
                );
                let buf = editor.active_buffer();
                let rope = buf.rope();
                let mut edits = Vec::new();
                for row in geom.min_row..=geom.max_row {
                    let lg = LineGraphemes::for_line(buf, row);
                    if let Some((sb, eb)) =
                        block_row_byte_span(&lg, geom.min_dcol, geom.max_dcol, tabstop)
                    {
                        let line_b = rope.line_to_byte(row);
                        let orig_str = &lg.line_text[sb..eb];
                        let toggled = toggle_case_str(orig_str);
                        edits.push(Edit::new(
                            ByteIdx(line_b + sb),
                            ByteIdx(line_b + eb),
                            toggled,
                        ));
                    }
                }
                if !edits.is_empty() {
                    let cs = ChangeSet::from_edits(edits, rope)?;
                    let tx = Transaction::new(cs, Some(cur), Some(cur), None, TxOrigin::User);
                    editor.commit_active(tx)?;
                }
                let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
                let g = lg.display_col_to_grapheme(geom.min_dcol, tabstop);
                set_cursor_row_char_col(editor, geom.min_row, lg.grapheme_to_char_col(g, false));
                return Ok(());
            }
            let range = visual_linear_range(editor.active_buffer(), vkind, vis.anchor, cur);
            let buf = editor.active_buffer();
            let rope = buf.rope();
            let s_char = range.start.0.min(rope.len_chars());
            let e_char = range.end.0.min(rope.len_chars());
            if s_char < e_char {
                let sb = rope.char_to_byte(s_char);
                let eb = rope.char_to_byte(e_char);
                let orig = rope.slice(s_char..e_char).to_string();
                let toggled = toggle_case_str(&orig);
                let cs = ChangeSet::single(Edit::new(ByteIdx(sb), ByteIdx(eb), toggled), rope)?;
                let tx =
                    Transaction::new(cs, Some(cur), Some(CharIdx(s_char)), None, TxOrigin::User);
                editor.commit_active(tx)?;
                clamp_cursor_to_normal_grapheme(editor);
            }
            if !self.replaying_dot {
                self.last_change = Some(RepeatableEdit::VisualEdit {
                    kind: vkind,
                    row_span: range.end_row.saturating_sub(range.start_row),
                    col_span: range.end.0.saturating_sub(range.start.0),
                    op: VisualRepeatOp::ToggleCase,
                });
            }
            return Ok(());
        }

        let (row, char_col) = cursor_row_char_col(editor);
        let orig_cursor = editor.cursor();
        let buf = editor.active_buffer();
        let lg = LineGraphemes::for_line(buf, row);
        if lg.is_empty() {
            return Ok(());
        }
        let g = lg.char_col_to_grapheme(char_col);
        if g >= lg.len() {
            return Ok(());
        }
        let n = count.min(lg.len() - g);
        let rope = buf.rope();
        let line_start_byte = rope.line_to_byte(row);
        let line_start_char = rope.line_to_char(row);
        let (sb, _) = lg.grapheme_byte_range(g);
        let (_, eb) = lg.grapheme_byte_range(g + n - 1);
        let toggled = toggle_case_str(&lg.line_text[sb..eb]);
        let end_g = (g + n).min(lg.max_normal_grapheme());
        let new_cursor = CharIdx(line_start_char + lg.grapheme_to_char_col(end_g, false));
        let cs = ChangeSet::single(
            Edit::new(
                ByteIdx(line_start_byte + sb),
                ByteIdx(line_start_byte + eb),
                toggled,
            ),
            rope,
        )?;
        let tx = Transaction::new(
            cs,
            Some(orig_cursor),
            Some(new_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;
        if !self.replaying_dot {
            self.last_change = Some(RepeatableEdit::ToggleCaseChar(count));
        }
        Ok(())
    }
}
