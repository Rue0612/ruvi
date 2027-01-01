//! Executing Ex commands, `:s` with confirm, and `:set`.

use super::*;

impl ModalEngine {
    pub(crate) fn execute_quickfix_select_current(
        &mut self,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let qf_win = editor.active_window();
        let qf_win_id = qf_win.id;
        let Some(qf_kind) = qf_win.qf_kind else {
            return Ok(DispatchOutcome::Continue);
        };
        let row = editor.cursor_row_byte_col().0.0;
        let origin_opt = qf_win.qf_origin_window;

        let entry = match qf_kind {
            QfWindowKind::Quickfix => editor.quickfix_mut().select(row).cloned(),
            QfWindowKind::Location(loc_win_id) => editor
                .window(loc_win_id)
                .and_then(|w| w.loclist.entries().get(row).cloned()),
        };

        let Some(entry) = entry else {
            return Err(ModalError::NoQuickfixEntry);
        };

        self.exit_visual_on_focus_change();
        let active_tab_wids = editor
            .tabs()
            .get(&editor.active_tab_id())
            .cloned()
            .unwrap_or_default();

        let is_editing_window = |id: WindowId| -> bool {
            id != qf_win_id && editor.window(id).is_some_and(|w| w.qf_kind.is_none())
        };
        // A list in its own tab (`[windows] lists = "tab"`) jumps back to the
        // window it was opened from, in whatever tab that is.
        let lists_in_tabs = editor.window_placement().mode_for(WindowKind::List) == WindowOpen::Tab;
        let reachable = |id: WindowId| lists_in_tabs || active_tab_wids.contains(&id);

        let target_win = origin_opt
            .filter(|&id| is_editing_window(id) && reachable(id))
            .or_else(|| {
                active_tab_wids
                    .iter()
                    .copied()
                    .find(|&id| is_editing_window(id))
            })
            .or_else(|| {
                lists_in_tabs
                    .then(|| {
                        editor.tab_order().iter().find_map(|tab| {
                            editor
                                .tabs()
                                .get(tab)?
                                .iter()
                                .copied()
                                .find(|&id| is_editing_window(id))
                        })
                    })
                    .flatten()
            })
            // The window it came from is gone: the entry gets its own tab.
            .unwrap_or(qf_win_id);

        editor.focus_window(target_win);
        if let QfWindowKind::Location(owner) = qf_kind {
            if let Some(list) = editor.loclist_mut(owner) {
                list.select(row);
            }
            editor.jump_to_loclist_entry(owner, &entry)?;
        } else {
            editor.jump_to_quickfix_entry(&entry)?;
        }
        Ok(DispatchOutcome::Continue)
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn run_ex_command(
        &mut self,
        cmd: ExCommand,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        match cmd {
            ExCommand::NoOp => Ok(DispatchOutcome::Continue),
            ExCommand::Quit => self.quit_or_close_window(editor),
            ExCommand::ForceQuit => self.force_quit(editor),
            ExCommand::Write(path) => {
                self.save_buffer(editor, path.as_deref(), false)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::ForceWrite(path) => {
                self.save_buffer(editor, path.as_deref(), true)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::WriteQuit => {
                self.save_buffer(editor, None, false)?;
                self.quit_or_close_window(editor)
            }
            ExCommand::ForceWriteQuit => {
                self.save_buffer(editor, None, true)?;
                self.quit_or_close_window(editor)
            }
            ExCommand::Exit => {
                if editor.active_buffer().is_dirty() {
                    self.save_buffer(editor, None, false)?;
                }
                self.quit_or_close_window(editor)
            }
            ExCommand::ForceExit => {
                if editor.active_buffer().is_dirty() {
                    self.save_buffer(editor, None, true)?;
                }
                self.quit_or_close_window(editor)
            }
            ExCommand::CQuit => Ok(DispatchOutcome::CQuit),
            ExCommand::NoHighlight => {
                self.search_engine.clear_highlight();
                self.search_highlight_active = false;
                self.last_current_match = None;
                editor.clear_search_highlights();
                self.status_message.clear();
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::Edit(path) => {
                if path.is_none() && self.confirm_on_ex && editor.active_buffer().is_dirty() {
                    self.start_confirm_prompt(ExCommand::Edit(path), None, editor);
                    return Ok(DispatchOutcome::Continue);
                }
                if let Some(p) = path {
                    self.exit_visual_on_focus_change();
                    self.open_file_and_warn(editor, Path::new(&p))?;
                } else {
                    if editor.active_buffer().is_dirty() {
                        return Err(ModalError::DirtyBuffer);
                    }
                    self.exit_visual_on_focus_change();
                    let bid = editor.active_buffer_id();
                    editor.reload_buffer_from_disk(bid)?;
                    self.warn_if_guarded(editor);
                }
                self.sync_search_highlights(editor, None);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::Split(path) => {
                self.open_split(SplitAxis::Horizontal, path.as_deref(), editor)
            }
            ExCommand::VSplit(path) => {
                self.open_split(SplitAxis::Vertical, path.as_deref(), editor)
            }
            ExCommand::Close => {
                self.close_or_ask(ExCommand::Close, editor, EditorState::close_active_window)
            }
            ExCommand::Only => {
                self.exit_visual_on_focus_change();
                editor.only_active_window().map_err(map_layout_error)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::Pin => {
                let _ = editor.pin(editor.active_buffer_id());
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::TabNew(path) => {
                self.exit_visual_on_focus_change();
                if let Some(p) = path {
                    self.open_file_and_warn(editor, Path::new(&p))?;
                    // A tab asked for by name is kept.
                    let _ = editor.pin(editor.active_buffer_id());
                } else {
                    editor.new_tab();
                }
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::TabClose => {
                self.close_or_ask(ExCommand::TabClose, editor, EditorState::close_tab)
            }
            ExCommand::TabNext | ExCommand::BufNext => {
                self.exit_visual_on_focus_change();
                editor.next_tab();
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::TabPrev | ExCommand::BufPrev => {
                self.exit_visual_on_focus_change();
                editor.prev_tab();
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CNext => {
                let entry = editor
                    .quickfix_mut()
                    .next()
                    .cloned()
                    .ok_or(ModalError::NoQuickfixEntry)?;
                Self::jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CPrev => {
                let entry = editor
                    .quickfix_mut()
                    .prev()
                    .cloned()
                    .ok_or(ModalError::NoQuickfixEntry)?;
                Self::jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CFirst => {
                let entry = editor
                    .quickfix_mut()
                    .first()
                    .cloned()
                    .ok_or(ModalError::NoQuickfixEntry)?;
                Self::jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CLast => {
                let entry = editor
                    .quickfix_mut()
                    .last()
                    .cloned()
                    .ok_or(ModalError::NoQuickfixEntry)?;
                Self::jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CC(idx) => {
                let entry = match idx {
                    Some(n) => editor.quickfix_mut().select(n.saturating_sub(1)).cloned(),
                    None => editor.quickfix().current().cloned(),
                }
                .ok_or(ModalError::NoQuickfixEntry)?;
                Self::jump_qf_from_ex(editor, QfWindowKind::Quickfix, &entry)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::COpen => {
                self.exit_visual_on_focus_change();
                editor.open_quickfix_window(QfWindowKind::Quickfix);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::CClose => {
                self.exit_visual_on_focus_change();
                editor.close_quickfix_window(QfWindowKind::Quickfix);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LNext => Self::jump_in_loclist(editor, |list| list.next().cloned()),
            ExCommand::LPrev => Self::jump_in_loclist(editor, |list| list.prev().cloned()),
            ExCommand::LFirst => Self::jump_in_loclist(editor, |list| list.first().cloned()),
            ExCommand::LLast => Self::jump_in_loclist(editor, |list| list.last().cloned()),
            ExCommand::LL(idx) => Self::jump_in_loclist(editor, |list| match idx {
                Some(n) => list.select(n.saturating_sub(1)).cloned(),
                None => list.current().cloned(),
            }),
            ExCommand::LOpen => {
                self.exit_visual_on_focus_change();
                let wid = editor.loclist_window();
                editor.open_quickfix_window(QfWindowKind::Location(wid));
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LClose => {
                self.exit_visual_on_focus_change();
                let wid = editor.loclist_window();
                editor.close_quickfix_window(QfWindowKind::Location(wid));
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::DiffThis => {
                editor.set_active_diff(true);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::DiffOff { all } => {
                if all {
                    editor.diffoff_tab();
                } else {
                    editor.set_active_diff(false);
                }
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::DiffSplit(path) => {
                self.exit_visual_on_focus_change();
                let left = editor.active_window_id();
                let right =
                    editor.open_window(WindowKind::Diff, SplitAxis::Vertical, editor.splitright());
                let id = editor.open_file_hidden(Path::new(&path))?;
                editor.switch_buffer(id);
                self.warn_if_guarded(editor);
                editor.enable_diff_pair(left, right);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::WindoDiffThis => {
                let wids = editor
                    .tabs()
                    .get(&editor.active_tab_id())
                    .cloned()
                    .unwrap_or_default();
                let orig = editor.active_window_id();
                for wid in wids {
                    editor.focus_window(wid);
                    editor.set_active_diff(true);
                }
                editor.focus_window(orig);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::SetScrollbind(val) => {
                let wid = editor.active_window_id();
                let target = val.unwrap_or_else(|| !editor.active_window().scrollbind);
                editor.set_window_scrollbind(wid, target);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::EditForce(path) => {
                self.exit_visual_on_focus_change();
                if let Some(p) = path {
                    self.open_file_and_warn(editor, Path::new(&p))?;
                } else {
                    let bid = editor.active_buffer_id();
                    editor.reload_buffer_from_disk(bid)?;
                    self.warn_if_guarded(editor);
                }
                self.sync_search_highlights(editor, None);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::QuitAll => {
                if editor.any_dirty() {
                    if self.confirm_on_ex {
                        self.start_confirm_prompt(ExCommand::QuitAll, None, editor);
                        Ok(DispatchOutcome::Continue)
                    } else {
                        Err(ModalError::DirtyBuffer)
                    }
                } else {
                    Ok(DispatchOutcome::Quit)
                }
            }
            ExCommand::ForceQuitAll => Ok(DispatchOutcome::Quit),
            ExCommand::WriteAll => {
                crate::overwrite::save_all(editor)?;
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::LspRename(name) => Ok(DispatchOutcome::Custom(CommandId::new(format!(
                "{}{name}",
                crate::LSP_RENAME_TO_PREFIX
            )))),
            cmd @ (ExCommand::Trust(_)
            | ExCommand::CheckHealth
            | ExCommand::LspInfo
            | ExCommand::LspRestart(_)
            | ExCommand::Plugins
            | ExCommand::PluginRestart(_)
            | ExCommand::WorkingDir(_)
            | ExCommand::ColorScheme { .. }) => Ok(DispatchOutcome::Custom(
                ex::lifecycle_command_id(&cmd).unwrap_or_else(|| CommandId::new("")),
            )),
            ExCommand::WriteQuitAll => {
                crate::overwrite::save_all(editor)?;
                Ok(DispatchOutcome::Quit)
            }
            ExCommand::AnswerConfirm(choice) => self.answer_confirm(choice, editor),
            ExCommand::AnswerOverwrite(answer) => self.answer_overwrite(answer, editor),
            ExCommand::BufDelete { force } => {
                self.exit_visual_on_focus_change();
                let bid = editor.active_buffer_id();
                if !force && editor.active_buffer().is_dirty() {
                    self.ask_before_closing(ExCommand::BufDelete { force: false }, bid, editor);
                    return Ok(DispatchOutcome::Continue);
                }
                editor.close_file(bid);
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::BufList => {
                let active_id = editor.active_buffer_id();
                let mut entries = Vec::new();
                for bid in editor.listed_buffer_ids() {
                    if let Some(buf) = editor.buffer(bid) {
                        let marker = if bid == active_id { "%a" } else { "  " };
                        let dirty = if buf.is_dirty() { "+" } else { " " };
                        let ro = if buf.readonly() { "RO" } else { "  " };
                        let name = buf.path().map_or_else(
                            || "[No Name]".to_owned(),
                            |p| ruvi_core::project::shown_from_cwd(p).display().to_string(),
                        );
                        entries.push(format!("{} {marker}{dirty}{ro} \"{name}\"", bid.0));
                    }
                }
                self.status_message.show(entries.join("\n"));
                Ok(DispatchOutcome::Continue)
            }
            ExCommand::Buffer(which) => self.go_to_open_file(which.as_deref(), editor),
            ExCommand::OpenNamed { line } => self.open_named_file(line, editor),
            ExCommand::Registers(names) => Ok(self.show_registers(&names, editor)),
            ExCommand::Marks(names) => self.show_marks(&names, editor),
            ExCommand::Jumps => Ok(self.show_jumps(editor)),
            ExCommand::SaveAs { path, force } => self.save_as(&path, force, editor),
            ExCommand::NewEmpty => Ok(self.open_empty(editor)),
            ExCommand::CharCode => Ok(self.show_char_code(editor)),
            ExCommand::FileInfo(count) => Ok(self.show_file_info(count, editor)),
            ExCommand::OpenPage => Self::open_page(editor),
            ExCommand::Undo(None) => self.run_action(Action::Undo(1), editor),
            ExCommand::Undo(Some(number)) => self.go_to_change(number, editor),
            ExCommand::Redo => self.run_action(Action::Redo(1), editor),
            ExCommand::TextState { back, distance } => self.go_to_text(back, distance, editor),
            ExCommand::Substitute(spec) => self.execute_substitute_ex(spec, editor),
            ExCommand::Confirm(inner) => {
                if crate::closing::needs_confirm_prompt(&inner, editor) {
                    let prev_confirm = self.confirm_on_ex;
                    self.confirm_on_ex = true;
                    let result = self.execute_ex_command(*inner, editor);
                    self.confirm_on_ex = prev_confirm;
                    result
                } else {
                    self.execute_ex_command(*inner, editor)
                }
            }
            ExCommand::Help(topic) => Ok(DispatchOutcome::OpenHelp(topic)),
            ExCommand::Messages(true) => Ok(self.clear_message_history_outcome()),
            ExCommand::Messages(false) => Ok(DispatchOutcome::OpenMessages),
            ExCommand::Packages => Ok(DispatchOutcome::Custom(CommandId::new("packages.open"))),
            ExCommand::Lines(command) => self.run_line_command(*command, editor),
            ExCommand::Program(program) => self.run_program(*program, editor),
            ExCommand::Sequence { first, rest, typed } => {
                self.run_sequence(*first, rest, typed, editor)
            }
            ExCommand::SetOption(op) => {
                self.apply_set_option(op, editor);
                Ok(DispatchOutcome::Continue)
            }
        }
    }

    pub(crate) fn execute_substitute_ex(
        &mut self,
        spec: SubstituteSpec,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let in_global = self.substitutes_in_global();
        let outcome = if in_global {
            self.substitute_in_global(&spec, editor).map(|()| None)
        } else {
            let last = self.search_engine.last_pattern();
            ex::execute_substitute(editor, &spec, last, self.search_engine.options()).map(Some)
        };
        if matches!(outcome, Ok(_) | Err(ModalError::PatternNotFound(_))) {
            self.remember_substitute(spec);
        }
        let Some(outcome) = outcome? else {
            return Ok(DispatchOutcome::Continue);
        };

        match outcome {
            SubstituteOutcome::Applied { message, .. }
            | SubstituteOutcome::CountOnly { message, .. } => {
                self.status_message.show(message);
                clamp_cursor_to_normal_grapheme(editor);
                self.sync_search_highlights(editor, None);
                Ok(DispatchOutcome::Continue)
            }
            SubstituteOutcome::NeedsConfirm(session) => {
                if session.is_finished() {
                    return Ok(DispatchOutcome::Continue);
                }
                self.ask_replacement(session, editor);
                Ok(DispatchOutcome::Continue)
            }
        }
    }

    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub(crate) fn apply_set_option(&mut self, op: SetOptionOp, editor: &mut EditorState) {
        match op {
            SetOptionOp::Bool { option, value } => match option {
                BoolOption::Wrap => {
                    let next = value.unwrap_or_else(|| !editor.active_window().options.wrap);
                    editor.window_options_mut().wrap = next;
                    let opts = editor.active_window().options.clone();
                    editor.set_window_options(opts);
                }
                BoolOption::Number => {
                    let next = value.unwrap_or_else(|| !editor.active_window().options.number);
                    editor.window_options_mut().number = next;
                }
                BoolOption::Relativenumber => {
                    let next =
                        value.unwrap_or_else(|| !editor.active_window().options.relativenumber);
                    editor.window_options_mut().relativenumber = next;
                }
                BoolOption::IgnoreCase => {
                    let opts = self.search_engine.options_mut();
                    opts.ignorecase = value.unwrap_or(!opts.ignorecase);
                }
                BoolOption::SmartCase => {
                    let opts = self.search_engine.options_mut();
                    opts.smartcase = value.unwrap_or(!opts.smartcase);
                }
                BoolOption::HlSearch => {
                    let next = {
                        let opts = self.search_engine.options_mut();
                        let v = value.unwrap_or(!opts.hlsearch);
                        opts.hlsearch = v;
                        v
                    };
                    if next {
                        self.search_engine.set_highlight_active(true);
                        self.search_highlight_active = self.search_engine.highlight_active();
                        self.sync_search_highlights(editor, self.last_current_match);
                    } else {
                        self.search_engine.clear_highlight();
                        self.search_highlight_active = false;
                        self.last_current_match = None;
                        editor.clear_search_highlights();
                    }
                }
                BoolOption::WrapScan => {
                    let opts = self.search_engine.options_mut();
                    opts.wrapscan = value.unwrap_or(!opts.wrapscan);
                }
                BoolOption::List => {
                    let next = value.unwrap_or_else(|| !editor.active_window().options.list);
                    editor.window_options_mut().list = next;
                }
                BoolOption::CursorLine => {
                    let next = value.unwrap_or_else(|| !editor.active_window().options.cursorline);
                    editor.window_options_mut().cursorline = next;
                }
                BoolOption::ScrollBind => {
                    let wid = editor.active_window_id();
                    let next = value.unwrap_or_else(|| !editor.active_window().scrollbind);
                    editor.set_window_scrollbind(wid, next);
                }
                BoolOption::ExpandTab => {
                    let bid = editor.active_buffer_id();
                    if let Some(buf) = editor.buffer_mut(bid) {
                        let next = value.unwrap_or(!buf.options().expandtab);
                        buf.options_mut().expandtab = next;
                    }
                }
                BoolOption::Confirm => {
                    self.confirm_on_ex = value.unwrap_or(!self.confirm_on_ex);
                }
                BoolOption::AutoRead => {
                    self.autoread = value.unwrap_or(!self.autoread);
                }
            },
            SetOptionOp::Number { option, value } => match option {
                NumberOption::TabStop => {
                    let clamped = u8::try_from(value).unwrap_or(64).clamp(1, 64);
                    editor.window_options_mut().tabstop = clamped;
                    let opts = editor.active_window().options.clone();
                    editor.set_window_options(opts);
                    let bid = editor.active_buffer_id();
                    if let Some(buf) = editor.buffer_mut(bid) {
                        buf.options_mut().tab_width = Some(clamped);
                    }
                }
                NumberOption::ShiftWidth => {
                    let clamped = u8::try_from(value).unwrap_or(64).clamp(1, 64);
                    let bid = editor.active_buffer_id();
                    if let Some(buf) = editor.buffer_mut(bid) {
                        buf.options_mut().shiftwidth = clamped;
                    }
                }
                NumberOption::ScrollOff => {
                    let clamped = u16::try_from(value).unwrap_or(u16::MAX);
                    editor.window_options_mut().scrolloff = clamped;
                    let opts = editor.active_window().options.clone();
                    editor.set_window_options(opts);
                }
            },
            SetOptionOp::IncCommand(mode) => {
                self.inccommand = mode;
            }
        }
    }

    /// Asks about the match `session` is at, and shows it.
    fn ask_replacement(&mut self, session: ConfirmSubstituteSession, editor: &mut EditorState) {
        if let Some(candidate) = session.current_candidate() {
            let rope = editor.active_buffer().rope();
            let at = CharIdx(rope.byte_to_char(candidate.abs_start.0));
            editor.set_cursor(at);
        }
        editor.set_replace_question(session.question());
        editor.set_search_highlights(BTreeMap::new(), session.current_highlight());
        self.status_message.clear();
        self.pending_sub_confirm = Some(session);
    }

    pub(crate) fn handle_confirm_key_action(
        &mut self,
        key: KeyPress,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        if self.pending_confirm.is_some() {
            return self.answer_confirm_key(key, editor);
        }

        if let Some(mut session) = self.pending_sub_confirm.take() {
            match session.handle_key(key) {
                ConfirmSubStep::Continue => {
                    self.ask_replacement(session, editor);
                    return Ok(DispatchOutcome::Continue);
                }
                ConfirmSubStep::Done | ConfirmSubStep::Quit => {
                    editor.set_replace_question(None);
                    editor.clear_search_highlights();
                    let outcome = session.commit(editor)?;
                    if let SubstituteOutcome::Applied { message, .. } = outcome {
                        self.status_message.show(message);
                    }
                    clamp_cursor_to_normal_grapheme(editor);
                    self.sync_search_highlights(editor, None);
                    return Ok(DispatchOutcome::Continue);
                }
            }
        }

        Ok(DispatchOutcome::Continue)
    }
}
