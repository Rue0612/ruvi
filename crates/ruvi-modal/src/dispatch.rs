//! Runs a resolved [`Action`] against the editor.

use super::*;

impl ModalEngine {
    /// Executes a typed [`Action`] against `editor`, updating modal state and returning
    /// a [`DispatchOutcome`] for host-level effects.
    pub fn execute_action(
        &mut self,
        action: Action,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let active_buf = editor.active_buffer_id();
        let entry_cursor = editor.cursor();
        if self.last_buffer_id != Some(active_buf) || self.last_cursor != Some(entry_cursor) {
            self.motion_state.curswant = None;
            self.motion_state.visual_curswant = None;
            self.typing.moved();
            if self.last_buffer_id != Some(active_buf) {
                self.pending_autoindent_row = None;
            }
        }

        // A command that starts in Normal mode spans every action until the
        // engine is back in Normal mode (e.g. "A…<Esc>", "v…d", ":s…<CR>").
        // Nested calls (dot-repeat, macros) belong to the outer command.
        let outermost = self.action_depth == 0;
        if outermost && self.mode == Mode::Normal {
            editor.set_undo_origin();
        }
        self.action_depth += 1;
        let res = self.dispatch_action(action, editor);
        self.action_depth -= 1;
        if outermost && self.mode == Mode::Normal {
            editor.clear_undo_origin();
        }
        match res {
            Ok(outcome) => {
                self.last_buffer_id = Some(editor.active_buffer_id());
                self.last_cursor = Some(editor.cursor());
                Ok(outcome)
            }
            Err(err) => {
                self.show_error(err.to_string());
                self.last_buffer_id = Some(editor.active_buffer_id());
                self.last_cursor = Some(editor.cursor());
                Err(err)
            }
        }
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn run_action(
        &mut self,
        action: Action,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        Self::check_typing_allowed(&action, editor)?;
        let vkind = match self.mode {
            Mode::Visual(k) => Some(k),
            Mode::Select => Some(VisualKind::Char),
            _ => None,
        };
        let allow_eol = self.mode == Mode::Insert;
        if allow_eol && self.before_insert_action(&action, editor)? {
            return Ok(DispatchOutcome::Continue);
        }

        match action {
            Action::Edit(command) => {
                self.run_edit_command(command, editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::InsertKey(key) => {
                self.run_insert_key(key, editor)?;
                Ok(DispatchOutcome::Continue)
            }
            // --- Motions ---
            Action::MoveLeft(count) => {
                self.apply_motion_action(MotionKind::Left, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::MoveRight(count) => {
                self.apply_motion_action(MotionKind::Right, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::MoveDown(count) => {
                self.apply_motion_action(MotionKind::Down, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::MoveUp(count) => {
                self.apply_motion_action(MotionKind::Up, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::WordForward(count) => {
                self.apply_motion_action(MotionKind::WordForward, count, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::WordBack(count) => {
                self.apply_motion_action(MotionKind::WordBack, count, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::WordEnd(count) => {
                self.apply_motion_action(MotionKind::WordEnd, count, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::LineStart => {
                self.apply_motion_action(MotionKind::LineStart, 1, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::FirstNonBlank => {
                self.apply_motion_action(MotionKind::FirstNonBlank, 1, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::LineEnd(count) => {
                self.apply_motion_action(MotionKind::LineEnd, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::BufferStart(line) => {
                self.apply_motion_action(MotionKind::BufferStart(line), 1, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::BufferEnd(line) => {
                self.apply_motion_action(MotionKind::BufferEnd(line), 1, editor, false, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::Motion { kind, count } => {
                self.apply_motion_action(kind, count, editor, allow_eol, vkind);
                Ok(DispatchOutcome::Continue)
            }
            Action::FeedKeys(keys) => {
                let was_feeding = std::mem::replace(&mut self.feeding_keys, true);
                let mut outcome = Ok(DispatchOutcome::Continue);
                for kp in keys {
                    let ctx = build_scope_ctx(editor);
                    for a in self.handle_key(kp, &ctx) {
                        outcome = self.dispatch_action(a, editor);
                        if outcome.is_err() {
                            break;
                        }
                    }
                }
                self.feeding_keys = was_feeding;
                outcome
            }
            action @ (Action::SurroundAdd { .. }
            | Action::SurroundDelete { .. }
            | Action::SurroundReplace { .. }) => {
                self.execute_surround(action, editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::SelectTextObject { spec, count } => {
                self.select_visual_text_object(spec, count, editor);
                Ok(DispatchOutcome::Continue)
            }

            // --- Scrolling & Viewport ---
            Action::ScrollHalfDown(c) => {
                scroll_half_page(editor, &mut self.motion_state, true, c);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollHalfUp(c) => {
                scroll_half_page(editor, &mut self.motion_state, false, c);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollPageDown(c) => {
                scroll_full_page(editor, &mut self.motion_state, true, c);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollPageUp(c) => {
                scroll_full_page(editor, &mut self.motion_state, false, c);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollLineDown(c) => {
                scroll_lines(editor, &mut self.motion_state, c.max(1).cast_signed());
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollLineUp(c) => {
                scroll_lines(editor, &mut self.motion_state, -c.max(1).cast_signed());
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollCursorCenter => {
                scroll_align_cursor(editor, AlignCursorRow::Center);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollCursorTop => {
                scroll_align_cursor(editor, AlignCursorRow::Top);
                Ok(DispatchOutcome::Continue)
            }
            Action::ScrollCursorBottom => {
                scroll_align_cursor(editor, AlignCursorRow::Bottom);
                Ok(DispatchOutcome::Continue)
            }
            Action::FoldClose(c) => fold_result(editor.fold_close(c)),
            Action::FoldOpen(c) => fold_result(editor.fold_open(c)),
            Action::FoldToggle(c) => fold_result(editor.fold_toggle(c)),
            Action::FoldOpenAll => {
                editor.fold_open_all();
                Ok(DispatchOutcome::Continue)
            }
            Action::FoldCloseAll => {
                editor.fold_close_all();
                Ok(DispatchOutcome::Continue)
            }

            // --- Mode & Editing ---
            Action::EnterInsert(pos) => {
                self.enter_insert(pos, editor)?;
                if !self.replaying_dot {
                    self.active_insert_kind = Some(ActiveInsertKind::Normal { pos, count: 1 });
                    self.active_insert_keys.clear();
                    self.active_insert_text.clear();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::EnterInsertCount(pos, count) => {
                self.enter_insert(pos, editor)?;
                if !self.replaying_dot {
                    self.active_insert_kind = Some(ActiveInsertKind::Normal {
                        pos,
                        count: count.max(1),
                    });
                    self.active_insert_keys.clear();
                    self.active_insert_text.clear();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ExitInsert => {
                self.exit_insert(editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::InsertChar(ch) => {
                self.insert_typed(ch, editor)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::InsertPaste(text) => {
                let normalized = normalize_paste_newlines(&text);
                if !normalized.is_empty() {
                    self.insert_text(&normalized, editor)?;
                    if !self.replaying_dot {
                        self.active_insert_text.push_str(&normalized);
                    }
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::Backspace => {
                if self.autopairs_backspace(editor)? || self.backspace_indent(editor)? {
                    return Ok(DispatchOutcome::Continue);
                }
                self.insert_backspace(editor)?;
                if !self.replaying_dot {
                    let _ = self.active_insert_text.pop();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::Newline => {
                if self.autopairs_enter(editor)? {
                    return Ok(DispatchOutcome::Continue);
                }
                self.insert_newline(editor)?;
                if !self.replaying_dot {
                    self.active_insert_text.push('\n');
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::DeleteCharUnderCursor(count) => {
                let on_fold = editor.closed_fold_at(cursor_row_char_col(editor).0);
                if on_fold.is_some() {
                    // `x` on a closed fold deletes the whole fold, like `dd`.
                    self.execute_apply_operator(
                        editor,
                        OperatorKind::Delete,
                        None,
                        1,
                        OperatorTarget::Linewise,
                    )?;
                } else {
                    self.delete_chars_under_cursor(editor, count.max(1))?;
                }
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::DeleteCharUnderCursor(count.max(1)));
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::DeleteCharBeforeCursor(count) => {
                let on_fold = editor.closed_fold_at(cursor_row_char_col(editor).0);
                if on_fold.is_some() {
                    // `x` on a closed fold deletes the whole fold, like `dd`.
                    self.execute_apply_operator(
                        editor,
                        OperatorKind::Delete,
                        None,
                        1,
                        OperatorTarget::Linewise,
                    )?;
                } else {
                    self.delete_chars_before_cursor(editor, count.max(1))?;
                }
                if !self.replaying_dot {
                    self.last_change = Some(RepeatableEdit::DeleteCharBeforeCursor(count.max(1)));
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ReplaceChar { ch, count } => {
                self.execute_replace_char(editor, ch, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::SubstituteChars { register, count } => {
                self.execute_substitute_chars(editor, register, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::SubstituteLines { register, count } => {
                self.execute_substitute_lines(editor, register, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::Paste {
                register,
                after,
                count,
            } => {
                self.execute_paste(editor, register, after, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::JoinLines {
                count,
                preserve_spaces,
            } => {
                self.execute_join_lines(editor, count.max(1), preserve_spaces)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::ToggleCaseChar(count) => {
                self.execute_toggle_case(editor, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::ApplyOperator {
                op,
                register,
                count,
                target,
            } => {
                self.execute_apply_operator(editor, op, register, count.max(1), target)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::Undo(count) => {
                for _ in 0..count.max(1) {
                    if editor.undo_active()?.is_none() {
                        break;
                    }
                }
                clamp_cursor_to_normal_grapheme(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::Redo(count) => {
                for _ in 0..count.max(1) {
                    if editor.redo_active()?.is_none() {
                        break;
                    }
                }
                clamp_cursor_to_normal_grapheme(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::RepeatLastChange(override_count) => {
                self.execute_repeat_last_change(editor, override_count)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::ClearSearchHighlight => {
                self.clear_search_highlight(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::EnterSearch(dir) => {
                if let Mode::Visual(_) = self.mode {
                    self.saved_visual_for_search = self.visual.take();
                }
                let origin = (editor.cursor(), editor.active_window().top_visual_row);
                self.search_engine.set_incsearch_origin(Some(origin));
                self.mode = Mode::Command;
                self.cmdline_kind = match dir {
                    SearchDirection::Forward => CmdlineKind::SearchForward,
                    SearchDirection::Backward => CmdlineKind::SearchBackward,
                };
                self.cmdline.clear();
                self.cmdline_cursor = 0;
                self.history_cursor = None;
                self.history_draft.clear();
                self.status_message.clear();
                Ok(DispatchOutcome::Continue)
            }
            Action::RepeatSearch { reverse, count } => {
                self.execute_repeat_search(editor, reverse, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }
            Action::SearchWordUnderCursor { forward, count } => {
                self.execute_word_search(editor, forward, count.max(1))?;
                Ok(DispatchOutcome::Continue)
            }

            // --- Visual Mode ---
            Action::EnterVisual(kind) => {
                if self.mode == Mode::Visual(kind) {
                    self.finish_visual_to_normal(editor);
                } else if let Mode::Visual(_) = self.mode {
                    self.mode = Mode::Visual(kind);
                    if let Some(ref mut vis) = self.visual {
                        vis.kind = kind;
                        vis.block_want_eol = false;
                    }
                } else {
                    self.mode = Mode::Visual(kind);
                    self.visual = Some(VisualState {
                        kind,
                        anchor: editor.cursor(),
                        block_want_eol: false,
                    });
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ExitVisual => {
                self.finish_visual_to_normal(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::VisualSwapEnd {
                horizontal_only_in_block,
            } => {
                self.execute_visual_swap_end(editor, horizontal_only_in_block);
                Ok(DispatchOutcome::Continue)
            }
            Action::VisualInsert(pos, count) => {
                if self.visual.is_some_and(|vis| vis.kind == VisualKind::Block) {
                    self.enter_visual_block_insert(editor, pos == InsertPos::After)?;
                    return Ok(DispatchOutcome::Continue);
                }
                self.leave_visual_to_insert(editor, pos);
                self.dispatch_action(Action::EnterInsertCount(pos, count), editor)
            }
            Action::ReselectVisual => {
                if let Some(last) = self.last_visual {
                    let max_char = editor.active_buffer().text_end().0;
                    let anchor = CharIdx(last.anchor.0.min(max_char));
                    let cursor = CharIdx(last.cursor.0.min(max_char));
                    editor.set_cursor(cursor);
                    let (row, col) = cursor_row_char_col(editor);
                    let on_break = col >= line_content_char_len(editor.active_buffer(), row);
                    let keeps_break = last.kind == VisualKind::Char && on_break;
                    if last.kind != VisualKind::Line && !keeps_break {
                        clamp_cursor_to_normal_grapheme(editor);
                    }
                    self.mode = Mode::Visual(last.kind);
                    self.visual = Some(VisualState {
                        kind: last.kind,
                        anchor,
                        block_want_eol: last.block_want_eol,
                    });
                }
                Ok(DispatchOutcome::Continue)
            }

            // --- Marks, JumpList, ChangeList, Macros ---
            Action::SetMark(name) => {
                if !editor.set_mark(name) {
                    self.show_message(format!("invalid mark name: '{name}'"));
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::JumpBack(count) => {
                for _ in 0..count.max(1) {
                    if !editor.jump_back()? {
                        break;
                    }
                }
                clamp_cursor_to_normal_grapheme(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::JumpForward(count) => {
                for _ in 0..count.max(1) {
                    if !editor.jump_forward()? {
                        break;
                    }
                }
                clamp_cursor_to_normal_grapheme(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::ChangeListOlder(count) => {
                let bid = editor.active_buffer_id();
                let mut target_pt = None;
                if let Some(buf) = editor.buffer_mut(bid) {
                    for _ in 0..count.max(1) {
                        if let Some(pt) = buf.changelist_mut().step_older() {
                            target_pt = Some(pt);
                        } else {
                            break;
                        }
                    }
                }
                if let Some(pt) = target_pt {
                    let char_idx = editor.active_buffer().point_to_char(pt);
                    editor.set_cursor(char_idx);
                    clamp_cursor_to_normal_grapheme(editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ChangeListNewer(count) => {
                let bid = editor.active_buffer_id();
                let mut target_pt = None;
                if let Some(buf) = editor.buffer_mut(bid) {
                    for _ in 0..count.max(1) {
                        if let Some(pt) = buf.changelist_mut().step_newer() {
                            target_pt = Some(pt);
                        } else {
                            break;
                        }
                    }
                }
                if let Some(pt) = target_pt {
                    let char_idx = editor.active_buffer().point_to_char(pt);
                    editor.set_cursor(char_idx);
                    clamp_cursor_to_normal_grapheme(editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::StartMacroRecord(reg) => {
                self.macro_recorder.start_recording(reg)?;
                Ok(DispatchOutcome::Continue)
            }
            Action::StopMacroRecord => {
                self.macro_recorder.stop_recording(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::PlayMacro { reg, count } => self.execute_play_macro(reg, count.max(1), editor),

            // --- Splits, Tabs, Quickfix, Diff ---
            Action::SplitWindow { axis, path } => self.open_split(axis, path.as_deref(), editor),
            Action::CloseWindow => self.execute_ex_command(ExCommand::Close, editor),
            Action::OnlyWindow => self.execute_ex_command(ExCommand::Only, editor),
            Action::CycleWindow { forward, count } => {
                self.exit_visual_on_focus_change();
                for _ in 0..count.max(1) {
                    if editor.focus_window_cycle(forward).is_none() {
                        break;
                    }
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::ResizeWindow {
                axis,
                delta_permille,
            } => {
                editor.resize_active_window(axis, delta_permille);
                Ok(DispatchOutcome::Continue)
            }
            Action::EqualizeWindows => {
                editor.equalize_windows();
                Ok(DispatchOutcome::Continue)
            }
            Action::PinTab => {
                let _ = editor.pin(editor.active_buffer_id());
                Ok(DispatchOutcome::Continue)
            }
            Action::SwitchRecentWindow => {
                self.exit_visual_on_focus_change();
                editor.switch_recent_window(Instant::now());
                Ok(DispatchOutcome::Continue)
            }
            Action::NextTab(None) => {
                self.exit_visual_on_focus_change();
                editor.next_tab();
                Ok(DispatchOutcome::Continue)
            }
            Action::NextTab(Some(number)) => {
                // As in Vim, a number without a tab does nothing.
                let tab = number
                    .checked_sub(1)
                    .and_then(|i| editor.tab_order().get(i));
                if let Some(&tab) = tab {
                    self.exit_visual_on_focus_change();
                    editor.switch_tab(tab);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::PrevTab(count) => {
                self.exit_visual_on_focus_change();
                for _ in 0..count.max(1) {
                    editor.prev_tab();
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::JumpDiffHunk { forward, count } => {
                self.jump_change(editor, forward, count);
                Ok(DispatchOutcome::Continue)
            }
            Action::JumpDiagnostic { forward, count } => {
                self.status_message.show(
                    editor
                        .jump_diagnostic(forward, count.max(1))
                        .unwrap_or_else(|| "No diagnostics found".to_owned()),
                );
                Ok(DispatchOutcome::Continue)
            }
            Action::OpenDiagnosticFloat => {
                if !editor.open_diagnostic_float(true) {
                    self.status_message.show("No diagnostics found".to_owned());
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::DiagnosticsToLoclist => {
                if editor.diagnostics_to_loclist() == 0 {
                    self.status_message.show("No diagnostics found".to_owned());
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::QuickfixSelectCurrent => self.execute_quickfix_select_current(editor),

            // --- Command / Ex / Lifecycle ---
            Action::EnterCommand => {
                self.mode = Mode::Command;
                self.cmdline_kind = CmdlineKind::Ex;
                self.cmdline.clear();
                self.cmdline_cursor = 0;
                self.history_cursor = None;
                self.history_draft.clear();
                self.status_message.clear();
                self.end_substitute_preview(editor);
                self.open_completion(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandComplete {
                next,
                history_fallback,
            } => {
                if self.mode == Mode::Command
                    && !self.cycle_completion(next, editor)
                    && history_fallback
                {
                    self.step_cmdline_history(!next, editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandCompleteDismiss => {
                self.dismiss_completion();
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandInput(ch) => {
                if self.mode == Mode::Command && !ch.is_control() {
                    self.type_in_cmdline(ch, editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandBackspace => {
                if self.mode == Mode::Command {
                    if self.cmdline.is_empty() && self.cmdline_cursor == 0 {
                        self.cancel_command_mode(editor);
                    } else if self.cmdline_cursor > 0 {
                        let cursor = self.cmdline_cursor.min(self.cmdline.len());
                        if let Some((prev_idx, _)) =
                            self.cmdline[..cursor].char_indices().next_back()
                        {
                            self.cmdline.remove(prev_idx);
                            self.cmdline_cursor = prev_idx;
                            self.history_cursor = None;
                            self.refresh_completion(editor);
                            self.on_cmdline_changed(editor);
                        }
                    }
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::CommandHistory { older } => {
                if self.mode == Mode::Command {
                    self.step_cmdline_history(older, editor);
                }
                Ok(DispatchOutcome::Continue)
            }
            Action::SubmitCommand => self.submit_command_mode(editor),
            Action::CancelCommand => {
                self.cancel_command_mode(editor);
                Ok(DispatchOutcome::Continue)
            }
            Action::ConfirmKey(key) => self.handle_confirm_key_action(key, editor),
            Action::Quit => self.execute_ex_command(ExCommand::Quit, editor),
            Action::ForceQuit => self.execute_ex_command(ExCommand::ForceQuit, editor),
            Action::Write(path) => self.execute_ex_command(ExCommand::Write(path), editor),
            Action::WriteQuit => self.execute_ex_command(ExCommand::WriteQuit, editor),
            Action::CQuit => self.execute_ex_command(ExCommand::CQuit, editor),
            Action::ToggleWrap => {
                let wrapped = editor.toggle_wrap();
                self.status_message.show(if wrapped {
                    "wrap enabled".to_owned()
                } else {
                    "wrap disabled".to_owned()
                });
                Ok(DispatchOutcome::ToggleWrap(wrapped))
            }
            Action::FocusWindow(dir) => {
                self.exit_visual_on_focus_change();
                let area = editor.last_layout_area();
                let nav_dir = match dir {
                    Direction::Left => NavDirection::Left,
                    Direction::Down => NavDirection::Down,
                    Direction::Up => NavDirection::Up,
                    Direction::Right => NavDirection::Right,
                };
                editor.focus_window_direction(nav_dir, area);
                Ok(DispatchOutcome::FocusWindow(dir))
            }
            Action::Suspend => Ok(DispatchOutcome::Suspend),
            Action::RunEx(cmd) => self.execute_ex_command(cmd, editor),
            Action::NoOp => Ok(DispatchOutcome::Continue),

            // --- Extensibility ---
            Action::Custom(id) => Ok(DispatchOutcome::Custom(id)),
            Action::OperatorHook(id) => {
                let Some(hook) = self.operator_hooks.get(&id).cloned() else {
                    return Err(ModalError::HookError(format!(
                        "unregistered operator hook: {}",
                        id.as_str()
                    )));
                };
                let mut ctx = OperatorContext {
                    buffer_id: editor.active_buffer_id(),
                    editor,
                    range: None,
                    count: 1,
                    register: None,
                };
                hook.execute(&mut ctx)?;
                Ok(DispatchOutcome::Continue)
            }
        }
    }

    pub(crate) fn apply_motion_action(
        &mut self,
        kind: MotionKind,
        count: usize,
        editor: &mut EditorState,
        allow_eol: bool,
        vkind: Option<VisualKind>,
    ) {
        let past_end = allow_eol || self.reaches_line_break(kind);
        let _ = execute_motion(kind, count, editor, &mut self.motion_state, past_end, vkind);
        if self.mode == Mode::Insert {
            self.pending_autoindent_row = None;
            self.typing.moved();
        }
        if vkind == Some(VisualKind::Block)
            && let Some(ref mut vis) = self.visual
        {
            match kind {
                MotionKind::LineEnd | MotionKind::VisualLineEnd => {
                    vis.block_want_eol = true;
                }
                MotionKind::Down
                | MotionKind::Up
                | MotionKind::VisualLineDown
                | MotionKind::VisualLineUp
                | MotionKind::BufferStart(_)
                | MotionKind::BufferEnd(_) => {}
                _ => {
                    vis.block_want_eol = false;
                }
            }
        }
    }
}
