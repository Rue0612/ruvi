//! Command-line editing, history, incsearch and search jumps.

use ruvi_core::file_lines::text_end;
use ruvi_core::project::shown_from_cwd;

use super::*;
use crate::ex::Typed;

/// Said when `sa` got a search that came back to the cursor.
const NOTHING_TO_SURROUND: &str = "Nothing to surround: the match is at the cursor";

impl ModalEngine {
    pub(crate) fn on_cmdline_changed(&mut self, editor: &mut EditorState) {
        match self.cmdline_kind {
            CmdlineKind::Ex => self.update_substitute_preview(editor),
            CmdlineKind::SearchForward | CmdlineKind::SearchBackward => {
                self.end_substitute_preview(editor);
                let dir = match self.cmdline_kind {
                    CmdlineKind::SearchForward => SearchDirection::Forward,
                    CmdlineKind::SearchBackward => SearchDirection::Backward,
                    CmdlineKind::Ex => unreachable!(),
                };
                if self.cmdline.is_empty() {
                    if let Some((orig_cursor, orig_top)) = self.search_engine.incsearch_origin() {
                        editor.set_cursor(orig_cursor);
                        editor.set_active_top_visual_row(orig_top);
                    }
                    editor.clear_search_highlights();
                    return;
                }
                let origin_byte = self.incsearch_origin_byte(editor);
                let bid = editor.active_buffer_id();
                if let Ok(jump) = self.search_engine.preview_incsearch_in(
                    bid,
                    editor.active_buffer(),
                    origin_byte,
                    &self.cmdline,
                    dir,
                ) {
                    editor.set_cursor(jump.match_info.start_char);
                    if let Some((hl, starts, cur)) =
                        self.search_engine.preview_highlights_shared_in(
                            bid,
                            editor.active_buffer(),
                            &self.cmdline,
                            Some(jump.match_info),
                        )
                    {
                        editor.set_search_highlights_shared(hl, starts, cur);
                    }
                } else {
                    if let Some((orig_cursor, orig_top)) = self.search_engine.incsearch_origin() {
                        editor.set_cursor(orig_cursor);
                        editor.set_active_top_visual_row(orig_top);
                    }
                    editor.clear_search_highlights();
                }
            }
        }
    }

    pub(crate) fn type_in_cmdline(&mut self, ch: char, editor: &mut EditorState) {
        let pos = self.cmdline_cursor.min(self.cmdline.len());
        self.cmdline.insert(pos, ch);
        self.cmdline_cursor = pos + ch.len_utf8();
        self.history_cursor = None;
        self.refresh_completion(editor);
        self.on_cmdline_changed(editor);
    }

    pub(crate) fn incsearch_origin_byte(&self, editor: &EditorState) -> usize {
        let rope = editor.active_buffer().rope();
        let origin_char = self
            .search_engine
            .incsearch_origin()
            .map_or_else(|| editor.cursor(), |(c, _)| c);
        rope.char_to_byte(origin_char.0.min(text_end(rope).0))
    }

    pub(crate) fn step_cmdline_history(&mut self, older: bool, editor: &mut EditorState) {
        let history = match self.cmdline_kind {
            CmdlineKind::Ex => &self.ex_history,
            CmdlineKind::SearchForward | CmdlineKind::SearchBackward => {
                self.search_engine.history()
            }
        };
        if history.is_empty() {
            return;
        }
        if older {
            let next_idx = match self.history_cursor {
                None => {
                    self.history_draft = self.cmdline.clone();
                    history.len() - 1
                }
                Some(0) => 0,
                Some(idx) => idx - 1,
            };
            self.history_cursor = Some(next_idx);
            self.cmdline = history[next_idx].clone();
            self.cmdline_cursor = self.cmdline.len();
        } else {
            let Some(idx) = self.history_cursor else {
                return;
            };
            if idx + 1 < history.len() {
                let next_idx = idx + 1;
                self.history_cursor = Some(next_idx);
                self.cmdline = history[next_idx].clone();
                self.cmdline_cursor = self.cmdline.len();
            } else {
                self.history_cursor = None;
                self.cmdline = std::mem::take(&mut self.history_draft);
                self.cmdline_cursor = self.cmdline.len();
            }
        }
        self.refresh_completion(editor);
        self.on_cmdline_changed(editor);
    }

    pub(crate) fn cancel_command_mode(&mut self, editor: &mut EditorState) {
        self.grammar.search_count = None;
        self.cmdline.clear();
        self.cmdline_cursor = 0;
        self.history_cursor = None;
        self.history_draft.clear();
        self.end_substitute_preview(editor);

        if self.cmdline_kind == CmdlineKind::Ex {
            self.mode = Mode::Normal;
            return;
        }

        if let Some((orig_cursor, orig_top)) = self.search_engine.take_incsearch_origin() {
            editor.set_cursor(orig_cursor);
            editor.set_active_top_visual_row(orig_top);
        }
        if self.grammar.pending_op.is_some() {
            self.grammar.clear();
        }
        if let Some(vis) = self.saved_visual_for_search.take() {
            self.mode = Mode::Visual(vis.kind);
            self.visual = Some(vis);
        } else {
            self.mode = Mode::Normal;
        }
        self.cmdline_kind = CmdlineKind::Ex;
        self.sync_search_highlights(editor, self.last_current_match);
    }

    fn record_ex_history(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            self.last_ex = Some(trimmed.to_owned());
            if self.ex_history.last().is_none_or(|last| last != trimmed) {
                self.ex_history.push(trimmed.to_owned());
                if self.ex_history.len() > MAX_SEARCH_HISTORY {
                    let excess = self.ex_history.len() - MAX_SEARCH_HISTORY;
                    self.ex_history.drain(..excess);
                }
            }
        }
    }

    /// Exits `:` Command mode, records the command in Ex history, and returns
    /// the parsed [`ExCommand`] without executing it. Returns `None` without
    /// changing state if Command mode is not an Ex command line, if the
    /// command is a user command, or if parsing fails.
    pub fn take_submitted_ex_command(&mut self, editor: &mut EditorState) -> Option<ExCommand> {
        if self.mode != Mode::Command || self.cmdline_kind != CmdlineKind::Ex {
            return None;
        }
        if self.user_command(&self.cmdline).is_some() {
            return None;
        }
        let typed = Typed::new(self.host_follows());
        let cmd = ExCommand::parse(&self.cmdline).ok()?.typed(typed);
        let raw = std::mem::take(&mut self.cmdline);
        self.cmdline_cursor = 0;
        self.history_cursor = None;
        self.history_draft.clear();
        self.end_substitute_preview(editor);
        self.cmdline_kind = CmdlineKind::Ex;
        self.grammar.search_count = None;
        self.mode = Mode::Normal;
        self.record_ex_history(&raw);
        Some(cmd)
    }

    pub(crate) fn submit_command_mode(
        &mut self,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let raw = std::mem::take(&mut self.cmdline);
        self.cmdline_cursor = 0;
        self.history_cursor = None;
        self.history_draft.clear();
        self.end_substitute_preview(editor);

        let kind = self.cmdline_kind;
        self.cmdline_kind = CmdlineKind::Ex;
        let search_count = self.grammar.search_count.take().unwrap_or(1).max(1);

        if kind == CmdlineKind::Ex {
            self.mode = Mode::Normal;
            self.record_ex_history(&raw);
            return self.run_ex_line(&raw, editor);
        }

        let dir = match kind {
            CmdlineKind::SearchForward => SearchDirection::Forward,
            CmdlineKind::SearchBackward => SearchDirection::Backward,
            CmdlineKind::Ex => unreachable!(),
        };

        let origin = self.search_engine.take_incsearch_origin();
        if let Some((orig_cursor, _)) = origin {
            editor.set_cursor(orig_cursor);
        }
        let rope_len = editor.active_buffer().text_end().0;
        let orig_cursor =
            origin.map_or_else(|| editor.cursor(), |(c, _)| CharIdx(c.0.min(rope_len)));
        let from_byte = editor
            .active_buffer()
            .rope()
            .char_to_byte(orig_cursor.0.min(rope_len));

        let search_count = self.take_operator_search_count(search_count);
        let search_res = self.search_engine.execute_search_in(
            editor.active_buffer_id(),
            editor.active_buffer(),
            from_byte,
            &raw,
            dir,
            search_count,
        );

        match search_res {
            Ok(jump) => {
                self.last_search = self.search_engine.last_pattern().map(str::to_owned);
                self.search_highlight_active = self.search_engine.highlight_active();
                self.last_current_match = Some(jump.match_info);
                self.finish_search_jump(editor, orig_cursor, jump, dir)
            }
            Err(err) => {
                if let Some((oc, orig_top)) = origin {
                    editor.set_cursor(oc);
                    editor.set_active_top_visual_row(orig_top);
                }
                if self.grammar.pending_op.is_some() {
                    self.grammar.clear();
                }
                if let Some(vis) = self.saved_visual_for_search.take() {
                    self.mode = Mode::Visual(vis.kind);
                    self.visual = Some(vis);
                } else {
                    self.mode = Mode::Normal;
                }
                self.search_highlight_active = self.search_engine.highlight_active();
                self.sync_search_highlights(editor, self.last_current_match);
                Err(err)
            }
        }
    }

    pub(crate) fn execute_repeat_search(
        &mut self,
        editor: &mut EditorState,
        reverse: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let rope = editor.active_buffer().rope();
        let from_byte = rope.char_to_byte(orig_cursor.0.min(text_end(rope).0));
        let dir = if reverse {
            self.search_engine.last_dir().reversed()
        } else {
            self.search_engine.last_dir()
        };

        let count = self.take_operator_search_count(count);
        let res = self.search_engine.repeat_last_in(
            editor.active_buffer_id(),
            editor.active_buffer(),
            from_byte,
            reverse,
            count,
        );

        match res {
            Ok(jump) => {
                self.last_search = self.search_engine.last_pattern().map(str::to_owned);
                self.search_highlight_active = self.search_engine.highlight_active();
                self.last_current_match = Some(jump.match_info);
                let _ = self.finish_search_jump(editor, orig_cursor, jump, dir)?;
                Ok(())
            }
            Err(err) => {
                if self.grammar.pending_op.is_some() {
                    self.grammar.clear();
                    self.mode = Mode::Normal;
                }
                Err(err)
            }
        }
    }

    pub(crate) fn execute_word_search(
        &mut self,
        editor: &mut EditorState,
        forward: bool,
        count: usize,
    ) -> Result<(), ModalError> {
        let orig_cursor = editor.cursor();
        let dir = if forward {
            SearchDirection::Forward
        } else {
            SearchDirection::Backward
        };
        let count = self.take_operator_search_count(count);
        let res = self.search_engine.search_word_under_cursor_in(
            editor.active_buffer_id(),
            editor.active_buffer(),
            orig_cursor,
            forward,
            count,
        );

        match res {
            Ok(jump) => {
                self.last_search = self.search_engine.last_pattern().map(str::to_owned);
                self.search_highlight_active = self.search_engine.highlight_active();
                self.last_current_match = Some(jump.match_info);
                let _ = self.finish_search_jump(editor, orig_cursor, jump, dir)?;
                Ok(())
            }
            Err(err) => {
                if self.grammar.pending_op.is_some() {
                    self.grammar.clear();
                    self.mode = Mode::Normal;
                }
                Err(err)
            }
        }
    }

    /// With a pending operator, folds the operator count into the search count
    /// (`2dn` == `d2n`), as Vim multiplies operator and motion counts.
    pub(crate) fn take_operator_search_count(&mut self, count: usize) -> usize {
        if self.grammar.pending_op.is_some() {
            let op_count = self.grammar.op_count.take().unwrap_or(1).max(1);
            count.max(1).saturating_mul(op_count)
        } else {
            count.max(1)
        }
    }

    pub(crate) fn finish_search_jump(
        &mut self,
        editor: &mut EditorState,
        orig_cursor: CharIdx,
        jump: SearchJump,
        dir: SearchDirection,
    ) -> Result<DispatchOutcome, ModalError> {
        if let Some(pending) = self.grammar.pending_op.take() {
            let op_c = self.grammar.op_count.take().unwrap_or(1);
            let reg = self.grammar.pending_register.take();
            self.grammar.clear();
            self.saved_visual_for_search = None;
            self.mode = Mode::Normal;

            let target = jump.match_info.start_char;
            let (start, end) = (orig_cursor.min(target), orig_cursor.max(target));
            match pending {
                PendingOperator::Builtin(op) if start < end => {
                    let buf = editor.active_buffer();
                    let (start_row, _) = char_idx_to_row_char_col(buf, start);
                    let (end_row, _) = char_idx_to_row_char_col(buf, end);
                    let range = ResolvedRange {
                        start,
                        end,
                        start_row,
                        end_row,
                        shape: RangeShape::Charwise,
                    };
                    self.apply_resolved_range_operator(editor, op, reg, op_c, None, range)?;
                }
                PendingOperator::SurroundAdd if start < end => {
                    let span = OperatorTarget::Span { start, end };
                    self.grammar.await_surround_char(span);
                }
                PendingOperator::SurroundAdd => {
                    self.grammar.surround_count = None;
                    self.show_error(NOTHING_TO_SURROUND.to_owned());
                }
                PendingOperator::Builtin(_) => {}
            }
            self.sync_search_highlights(editor, None);
            return Ok(DispatchOutcome::Continue);
        }

        if let Some(vis) = self.saved_visual_for_search.take() {
            self.mode = Mode::Visual(vis.kind);
            self.visual = Some(vis);
        } else if !self.mode.is_visual() {
            self.mode = Mode::Normal;
        }

        editor.set_cursor(jump.match_info.start_char);
        if !self.mode.is_visual() {
            clamp_cursor_to_normal_grapheme(editor);
        }
        if jump.wrapped {
            self.status_message.show(match dir {
                SearchDirection::Forward => "search hit BOTTOM, continuing at TOP".to_owned(),
                SearchDirection::Backward => "search hit TOP, continuing at BOTTOM".to_owned(),
            });
        } else {
            self.status_message.clear();
        }
        self.sync_search_highlights(editor, Some(jump.match_info));
        Ok(DispatchOutcome::Continue)
    }

    /// Highlights the search in the file the user went to, if the matches on
    /// record are another file's. Call before drawing.
    pub fn follow_active_buffer(&mut self, editor: &mut EditorState) {
        self.follow_substitute_marks(editor);
        if editor.search_buffer() != editor.active_buffer_id() {
            self.sync_search_highlights(editor, None);
        }
    }

    pub(crate) fn sync_search_highlights(
        &mut self,
        editor: &mut EditorState,
        current_match: Option<SearchMatch>,
    ) {
        let Some((hl, starts, cur)) = self.search_engine.project_highlights_shared_in(
            editor.active_buffer_id(),
            editor.active_buffer(),
            current_match,
        ) else {
            editor.clear_search_highlights();
            return;
        };
        editor.set_search_highlights_shared(hl, starts, cur);
    }

    pub(crate) fn save_buffer(
        &mut self,
        editor: &mut EditorState,
        path: Option<&str>,
        force: bool,
    ) -> Result<(), ModalError> {
        let target = path.map(Path::new);
        match editor.save_active(target, force) {
            Ok(saved_path) => {
                self.tell_written(&saved_path, editor);
                Ok(())
            }
            Err(io_err) => Err(ModalError::Io(io_err)),
        }
    }

    /// Says that the active buffer was written to `path`.
    pub(crate) fn tell_written(&mut self, path: &Path, editor: &EditorState) {
        let buf = editor.active_buffer();
        self.status_message.show(format!(
            "\"{}\" {}L, {}B written",
            shown_from_cwd(path).display(),
            buf.len_lines(),
            buf.len_bytes()
        ));
    }

    pub(crate) fn open_file_and_warn(
        &mut self,
        editor: &mut EditorState,
        path: &Path,
    ) -> Result<(), ModalError> {
        editor.open_file(path)?;
        self.warn_if_guarded(editor);
        Ok(())
    }

    pub(crate) fn warn_if_guarded(&mut self, editor: &EditorState) {
        if let Some(warning) = editor.active_buffer().guard_warning() {
            self.status_message.show(warning);
        }
    }
}
