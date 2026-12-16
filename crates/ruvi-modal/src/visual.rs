//! Leaving Visual mode, Visual text objects, `o` (swap the selection's ends)
//! and Visual block insert.

use super::*;

impl ModalEngine {
    pub(crate) fn finish_visual_to_normal(&mut self, editor: &mut EditorState) {
        if let Some(vis) = self.visual.take() {
            let cur = editor.cursor();
            self.last_visual = Some(LastVisualState {
                kind: vis.kind,
                anchor: vis.anchor,
                cursor: cur,
                block_want_eol: vis.block_want_eol,
            });
            record_visual_marks(editor, vis.anchor, cur);
        }
        self.mode = Mode::Normal;
        clamp_cursor_to_normal_grapheme(editor);
    }

    pub(crate) fn select_visual_text_object(
        &mut self,
        spec: TextObjectSpec,
        count: usize,
        editor: &mut EditorState,
    ) {
        if let TextObjectKind::Ai { id, search } = spec.kind {
            self.select_visual_ai_object(id, spec.inner, search, count, editor);
            return;
        }
        let Some(range) = resolve_text_object(
            spec,
            count,
            self.ai_n_lines(),
            editor.active_buffer(),
            editor.cursor(),
        ) else {
            return;
        };
        let buf = editor.active_buffer();
        let (start, end) = match range.shape {
            RangeShape::Linewise => {
                let s = CharIdx(buf.rope().line_to_char(range.start_row));
                let e_col = line_content_char_len(buf, range.end_row);
                let lg = LineGraphemes::for_line(buf, range.end_row);
                let e = if e_col == 0 {
                    CharIdx(buf.rope().line_to_char(range.end_row))
                } else {
                    CharIdx(
                        buf.rope().line_to_char(range.end_row)
                            + lg.grapheme_char_start(lg.max_normal_grapheme()),
                    )
                };
                (s, e)
            }
            RangeShape::Charwise => {
                let s = range.start;
                let e = if range.end > range.start {
                    let (r, c) = char_idx_to_row_char_col(buf, CharIdx(range.end.0 - 1));
                    let lg = LineGraphemes::for_line(buf, r);
                    let g = lg.char_col_to_grapheme(c).min(lg.max_normal_grapheme());
                    CharIdx(buf.rope().line_to_char(r) + lg.grapheme_char_start(g))
                } else {
                    range.start
                };
                (s, e)
            }
        };
        if let Some(ref mut vis) = self.visual {
            vis.anchor = start;
            vis.block_want_eol = false;
        }
        editor.set_cursor(end);
    }

    pub(crate) fn finish_visual_to_normal_if_active(&mut self, editor: &mut EditorState) {
        if self.visual.is_some() {
            self.finish_visual_to_normal(editor);
        }
    }

    pub(crate) fn execute_visual_swap_end(
        &mut self,
        editor: &mut EditorState,
        horizontal_only_in_block: bool,
    ) {
        let Some(ref mut vis) = self.visual else {
            return;
        };
        let cur = editor.cursor();
        if vis.kind == VisualKind::Block && horizontal_only_in_block {
            let buf = editor.active_buffer();
            let tabstop = editor.active_window().options.tabstop;
            let (a_row, a_ccol) = char_idx_to_row_char_col(buf, vis.anchor);
            let (c_row, c_ccol) = char_idx_to_row_char_col(buf, cur);
            let a_lg = LineGraphemes::for_line(buf, a_row);
            let c_lg = LineGraphemes::for_line(buf, c_row);
            let a_g = a_lg
                .char_col_to_grapheme(a_ccol)
                .min(a_lg.max_normal_grapheme());
            let c_g = c_lg
                .char_col_to_grapheme(c_ccol)
                .min(c_lg.max_normal_grapheme());
            let (a_dcol, _) = a_lg.grapheme_display_bounds(a_g, tabstop);
            let (c_dcol, _) = c_lg.grapheme_display_bounds(c_g, tabstop);

            let new_a_g = a_lg.display_col_to_grapheme(c_dcol, tabstop);
            let new_c_g = c_lg.display_col_to_grapheme(a_dcol, tabstop);
            let new_anchor =
                CharIdx(buf.rope().line_to_char(a_row) + a_lg.grapheme_to_char_col(new_a_g, false));
            let new_cur =
                CharIdx(buf.rope().line_to_char(c_row) + c_lg.grapheme_to_char_col(new_c_g, false));
            vis.anchor = new_anchor;
            editor.set_cursor(new_cur);
        } else {
            let old_anchor = vis.anchor;
            vis.anchor = cur;
            editor.set_cursor(old_anchor);
        }
    }

    pub(crate) fn enter_visual_block_insert(
        &mut self,
        editor: &mut EditorState,
        after: bool,
    ) -> Result<(), ModalError> {
        let Some(vis) = self.visual.take() else {
            return Ok(());
        };
        let buf = editor.active_buffer();
        let tabstop = editor.active_window().options.tabstop;
        let geom = compute_block_geometry(
            buf,
            vis.anchor,
            editor.cursor(),
            vis.block_want_eol,
            tabstop,
        );
        record_visual_marks(editor, vis.anchor, editor.cursor());
        self.last_visual = Some(LastVisualState {
            kind: VisualKind::Block,
            anchor: vis.anchor,
            cursor: editor.cursor(),
            block_want_eol: vis.block_want_eol,
        });

        let gid = editor.next_active_undo_group_id();
        self.mode = Mode::Insert;
        self.insert_undo_group = Some(gid);
        self.pending_autoindent_row = None;
        self.status_message.clear();
        self.motion_state.curswant = None;

        // Position cursor on `geom.min_row`:
        let orig_cursor = editor.cursor();
        let anchor_char_on_min_row = if after {
            if geom.want_eol {
                let col = line_content_char_len(editor.active_buffer(), geom.min_row);
                set_cursor_row_char_col(editor, geom.min_row, col);
                col
            } else {
                let target_dcol = geom.max_dcol + 1;
                let line_w = LineGraphemes::for_line(editor.active_buffer(), geom.min_row)
                    .total_display_width(tabstop);
                if line_w < target_dcol {
                    // Pad min_row with spaces so cursor visibly sits at `max_dcol + 1`
                    let pad = " ".repeat(target_dcol - line_w);
                    let buf = editor.active_buffer();
                    let line_start = buf.rope().line_to_char(geom.min_row);
                    let content_len = line_content_char_len(buf, geom.min_row);
                    let ins_char = line_start + content_len;
                    let ins_byte = buf.rope().char_to_byte(ins_char);
                    let new_cur = CharIdx(ins_char + pad.chars().count());
                    let cs = ChangeSet::single(
                        Edit::new(ByteIdx(ins_byte), ByteIdx(ins_byte), pad),
                        buf.rope(),
                    )?;
                    let tx = Transaction::new(
                        cs,
                        Some(orig_cursor),
                        Some(new_cur),
                        Some(gid),
                        TxOrigin::InsertGroup,
                    );
                    editor.commit_active(tx)?;
                    content_len + (target_dcol - line_w)
                } else {
                    let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
                    let col = display_col_to_insert_char_col(&lg, target_dcol, tabstop);
                    let pos =
                        CharIdx(editor.active_buffer().rope().line_to_char(geom.min_row) + col);
                    editor.set_cursor(pos);
                    col
                }
            }
        } else {
            let lg = LineGraphemes::for_line(editor.active_buffer(), geom.min_row);
            let col = display_col_to_insert_char_col(&lg, geom.min_dcol, tabstop);
            let pos = CharIdx(editor.active_buffer().rope().line_to_char(geom.min_row) + col);
            editor.set_cursor(pos);
            col
        };

        self.active_insert_keys.clear();
        self.active_insert_text.clear();
        self.active_insert_kind = Some(ActiveInsertKind::BlockInsert(BlockInsertSession {
            min_row: geom.min_row,
            max_row: geom.max_row,
            min_dcol: geom.min_dcol,
            max_dcol: geom.max_dcol,
            after,
            want_eol: geom.want_eol,
            anchor_char_on_min_row,
            is_change: false,
            keys: Vec::new(),
        }));
        Ok(())
    }
}
