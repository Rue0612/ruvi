//! Dot-repeat and macro playback.

use super::*;

impl ModalEngine {
    pub(crate) fn execute_repeat_last_change(
        &mut self,
        editor: &mut EditorState,
        override_count: Option<usize>,
    ) -> Result<(), ModalError> {
        let Some(last) = self.last_change.clone() else {
            return Ok(());
        };
        let prev_replaying = self.replaying_dot;
        self.replaying_dot = true;
        let res = self.run_repeatable_edit(last, editor, override_count);
        self.replaying_dot = prev_replaying;
        res
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn run_repeatable_edit(
        &mut self,
        edit: RepeatableEdit,
        editor: &mut EditorState,
        override_count: Option<usize>,
    ) -> Result<(), ModalError> {
        match edit {
            RepeatableEdit::NormalOperator {
                op,
                register,
                count,
                target,
            } => {
                let effective_c = override_count.unwrap_or(count).max(1);
                let final_target = match target {
                    OperatorTarget::Motion { motion, count: mc } => OperatorTarget::Motion {
                        motion,
                        count: override_count.unwrap_or(mc).max(1),
                    },
                    OperatorTarget::TextObject { spec, count: tc } => OperatorTarget::TextObject {
                        spec,
                        count: override_count.unwrap_or(tc).max(1),
                    },
                    other => other,
                };
                self.execute_apply_operator(editor, op, register, effective_c, final_target)?;
            }
            RepeatableEdit::InsertSession { pos, count, keys } => {
                let n = override_count.unwrap_or(count).max(1);
                self.enter_insert(pos, editor)?;
                self.active_insert_kind = Some(ActiveInsertKind::Normal { pos, count: n });
                self.active_insert_keys.clone_from(&keys);
                self.active_insert_text.clear();
                self.replay_insert_keys(&keys, editor)?;
            }
            RepeatableEdit::ChangeTarget {
                register,
                count,
                target,
                keys,
            } => {
                let effective_c = override_count.unwrap_or(count).max(1);
                let final_target = match target {
                    OperatorTarget::Motion { motion, count: mc } => OperatorTarget::Motion {
                        motion,
                        count: override_count.unwrap_or(mc).max(1),
                    },
                    OperatorTarget::TextObject { spec, count: tc } => OperatorTarget::TextObject {
                        spec,
                        count: override_count.unwrap_or(tc).max(1),
                    },
                    other => other,
                };
                self.execute_apply_operator(
                    editor,
                    OperatorKind::Change,
                    register,
                    effective_c,
                    final_target,
                )?;
                self.replay_insert_keys(&keys, editor)?;
            }
            RepeatableEdit::SubstituteChars {
                register,
                count,
                keys,
            } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_substitute_chars(editor, register, c)?;
                self.replay_insert_keys(&keys, editor)?;
            }
            RepeatableEdit::SubstituteLines {
                register,
                count,
                keys,
            } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_substitute_lines(editor, register, c)?;
                self.replay_insert_keys(&keys, editor)?;
            }
            RepeatableEdit::ReplaceChar { ch, count } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_replace_char(editor, ch, c)?;
            }
            RepeatableEdit::Surround(action) => {
                self.execute_surround(*action, editor)?;
            }
            RepeatableEdit::DeleteCharUnderCursor(count) => {
                let c = override_count.unwrap_or(count).max(1);
                self.delete_chars_under_cursor(editor, c)?;
            }
            RepeatableEdit::DeleteCharBeforeCursor(count) => {
                let c = override_count.unwrap_or(count).max(1);
                self.delete_chars_before_cursor(editor, c)?;
            }
            RepeatableEdit::Paste {
                register,
                after,
                count,
            } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_paste(editor, register, after, c)?;
            }
            RepeatableEdit::JoinLines {
                count,
                preserve_spaces,
            } => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_join_lines(editor, c, preserve_spaces)?;
            }
            RepeatableEdit::ToggleCaseChar(count) => {
                let c = override_count.unwrap_or(count).max(1);
                self.execute_toggle_case(editor, c)?;
            }
            RepeatableEdit::Program => {
                return Err(ModalError::Program(
                    "`.` runs no program: use ! with a motion, then !<CR> for the last program"
                        .to_owned(),
                ));
            }
            RepeatableEdit::Command(command) => {
                self.repeat_edit_command(command, override_count, editor)?;
            }
            RepeatableEdit::VisualEdit {
                kind,
                row_span,
                col_span,
                op,
            } => {
                let (cur_row, cur_col) = cursor_row_char_col(editor);
                let total_lines = editor.active_buffer().len_lines().max(1);
                let end_row = (cur_row + row_span).min(total_lines - 1);
                let anchor = editor.cursor();
                if kind == VisualKind::Block {
                    let tabstop = editor.active_window().options.tabstop;
                    let lg0 = LineGraphemes::for_line(editor.active_buffer(), cur_row);
                    let g0 = lg0
                        .char_col_to_grapheme(cur_col)
                        .min(lg0.max_normal_grapheme());
                    let (min_dcol, _) = lg0.grapheme_display_bounds(g0, tabstop);
                    let max_dcol = min_dcol + col_span.saturating_sub(1);
                    let geom = BlockGeometry {
                        min_row: cur_row,
                        max_row: end_row,
                        min_dcol,
                        max_dcol,
                        want_eol: false,
                    };
                    match op {
                        VisualRepeatOp::Delete => {
                            let entry = extract_block_entry(editor.active_buffer(), &geom, tabstop);
                            self.delete_block(editor, &geom, tabstop, None)?;
                            editor.delete_to_register(None, entry, geom.min_row < geom.max_row);
                        }
                        VisualRepeatOp::ReplaceChar(ch) => {
                            self.replace_block(editor, &geom, ch, tabstop)?;
                        }
                        VisualRepeatOp::BlockInsert {
                            after,
                            want_eol,
                            keys,
                        } => {
                            self.reselect_block(editor, &geom, anchor);
                            if let Some(vis) = &mut self.visual {
                                vis.block_want_eol = want_eol;
                            }
                            self.enter_visual_block_insert(editor, after)?;
                            self.replay_insert_keys(&keys, editor)?;
                        }
                        VisualRepeatOp::BlockChange { keys } => {
                            let end_lg = LineGraphemes::for_line(editor.active_buffer(), end_row);
                            let end_g = end_lg.display_col_to_grapheme(max_dcol, tabstop);
                            let end_c = end_lg.grapheme_to_char_col(end_g, false);
                            let end_cursor = CharIdx(
                                editor.active_buffer().rope().line_to_char(end_row) + end_c,
                            );
                            self.execute_block_visual_operator(
                                editor,
                                OperatorKind::Change,
                                None,
                                1,
                                anchor,
                                end_cursor,
                                false,
                            )?;
                            self.replay_insert_keys(&keys, editor)?;
                        }
                        VisualRepeatOp::Text(op) => {
                            self.reselect_block(editor, &geom, anchor);
                            self.apply_visual_text_operator(editor, op)?;
                        }
                        VisualRepeatOp::AddToNumber {
                            amount,
                            progressive,
                        } => {
                            self.reselect_block(editor, &geom, anchor);
                            self.add_to_selected_numbers(editor, amount, progressive)?;
                        }
                        _ => {}
                    }
                } else {
                    let end_cursor = if kind == VisualKind::Line {
                        CharIdx(editor.active_buffer().rope().line_to_char(end_row))
                    } else {
                        CharIdx(
                            (anchor.0 + col_span.saturating_sub(1))
                                .min(editor.active_buffer().text_end().0),
                        )
                    };
                    self.mode = Mode::Visual(kind);
                    self.visual = Some(VisualState {
                        kind,
                        anchor,
                        block_want_eol: false,
                    });
                    editor.set_cursor(end_cursor);
                    match op {
                        VisualRepeatOp::Delete => {
                            self.execute_visual_operator(editor, OperatorKind::Delete, None, 1)?;
                        }
                        VisualRepeatOp::Indent(levels) => {
                            self.execute_visual_operator(
                                editor,
                                OperatorKind::Indent,
                                None,
                                levels,
                            )?;
                        }
                        VisualRepeatOp::Dedent(levels) => {
                            self.execute_visual_operator(
                                editor,
                                OperatorKind::Dedent,
                                None,
                                levels,
                            )?;
                        }
                        VisualRepeatOp::Text(op) => {
                            self.apply_visual_text_operator(editor, op)?;
                        }
                        VisualRepeatOp::AddToNumber {
                            amount,
                            progressive,
                        } => self.add_to_selected_numbers(editor, amount, progressive)?,
                        VisualRepeatOp::Join { preserve_spaces } => {
                            self.execute_join_lines(editor, 1, preserve_spaces)?;
                        }
                        VisualRepeatOp::ReplaceChar(ch) => {
                            self.execute_replace_char(editor, ch, 1)?;
                        }
                        VisualRepeatOp::Change { keys } => {
                            self.execute_visual_operator(editor, OperatorKind::Change, None, 1)?;
                            self.replay_insert_keys(&keys, editor)?;
                        }
                        VisualRepeatOp::BlockInsert { .. } | VisualRepeatOp::BlockChange { .. } => {
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Selects the block from `anchor` to the last corner of `geom`.
    fn reselect_block(&mut self, editor: &mut EditorState, geom: &BlockGeometry, anchor: CharIdx) {
        let tabstop = editor.active_window().options.tabstop;
        let line = LineGraphemes::for_line(editor.active_buffer(), geom.max_row);
        let grapheme = line.display_col_to_grapheme(geom.max_dcol, tabstop);
        let col = line.grapheme_to_char_col(grapheme, false);
        self.mode = Mode::Visual(VisualKind::Block);
        self.visual = Some(VisualState {
            kind: VisualKind::Block,
            anchor,
            block_want_eol: false,
        });
        set_cursor_row_char_col(editor, geom.max_row, col);
    }

    pub(crate) fn replay_insert_keys(
        &mut self,
        keys: &[KeyPress],
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let mut exited = false;
        for &kp in keys {
            let ctx = build_scope_ctx(editor);
            let actions = self.handle_key(kp, &ctx);
            for a in actions {
                if a == Action::ExitInsert {
                    exited = true;
                }
                self.dispatch_action(a, editor)?;
            }
        }
        if !exited && self.mode == Mode::Insert {
            self.exit_insert(editor)?;
        }
        Ok(())
    }

    pub(crate) fn execute_play_macro(
        &mut self,
        reg: Option<char>,
        count: usize,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let Some((_played_reg, keys)) = self.macro_recorder.prepare_replay(reg, editor)? else {
            return Ok(DispatchOutcome::Continue);
        };
        if keys.is_empty() {
            return Ok(DispatchOutcome::Continue);
        }

        self.macro_recorder.enter_replay()?;
        let mut final_outcome = DispatchOutcome::Continue;

        let res: Result<DispatchOutcome, ModalError> = (|| {
            for _ in 0..count {
                for &kp in &keys {
                    self.macro_recorder.tick_step()?;
                    // Rebuild fresh ScopeContext from editor before EVERY replayed key (SPEC §3.2)
                    let ctx = build_scope_ctx(editor);
                    let actions = self.handle_key(kp, &ctx);
                    for action in actions {
                        let fed = self.feed_action(action, editor, Self::execute_action)?;
                        self.macro_recorder.stopped = fed.failed;
                        if fed.failed
                            || matches!(
                                fed.outcome,
                                DispatchOutcome::Quit
                                    | DispatchOutcome::CQuit
                                    | DispatchOutcome::Suspend
                            )
                        {
                            return Ok(fed.outcome);
                        }
                        final_outcome = fed.outcome;
                    }
                }
            }
            Ok(final_outcome)
        })();

        self.macro_recorder.exit_replay();
        res
    }
}
