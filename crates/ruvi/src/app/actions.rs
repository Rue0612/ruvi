//! Carrying out what the modal engine and the built-in features ask for:
//! actions, help topics, host requests and plugin events.

use super::read_only_view::open_messages;
use crate::*;

#[allow(clippy::too_many_arguments)]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn execute_actions(
    actions: Vec<Action>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut CrosstermFrontend,
    services: &mut RuntimeServices,
) -> Result<Option<i32>, UiError> {
    for action in actions {
        let could_save = matches!(
            &action,
            Action::Write(_)
                | Action::WriteQuit
                | Action::SubmitCommand
                | Action::ConfirmKey(_)
                | Action::RunEx(_)
        );
        let dirty_before: BTreeMap<BufferId, bool> = if could_save {
            editor
                .buffer_ids()
                .filter_map(|id| editor.buffer(id).map(|b| (id, b.is_dirty())))
                .collect()
        } else {
            BTreeMap::new()
        };

        if writes_active_buffer(&action, modal) {
            format_before_write(editor, modal, config, services);
        }
        let diff_jump = match action {
            Action::JumpDiffHunk { forward, .. } => {
                Some((forward, (editor.active_window().id, editor.cursor())))
            }
            _ => None,
        };

        let executed = modal.execute_action(action, editor);
        if let Some((forward, before)) = diff_jump {
            super::review::after_diff_jump(before, forward, editor, services);
        }
        match executed {
            Ok(outcome) => {
                if could_save && !matches!(outcome, DispatchOutcome::CQuit) {
                    let msg_is_written = modal
                        .status_message()
                        .is_some_and(|m| m.ends_with("written"));
                    let active_id = editor.active_buffer_id();
                    let ids: Vec<BufferId> = editor.buffer_ids().collect();
                    for bid in ids {
                        let is_clean_named = editor
                            .buffer(bid)
                            .is_some_and(|b| !b.is_dirty() && b.path().is_some());
                        if is_clean_named
                            && (dirty_before.get(&bid) == Some(&true)
                                || (bid == active_id && msg_is_written))
                        {
                            on_buffer_saved(bid, editor, services, config);
                        }
                    }
                }
                sync_buffer_services(editor, modal, services, config, false);

                match outcome {
                    DispatchOutcome::Quit => {
                        persist_state_on_exit(editor, modal, services, config);
                        if let Some(lsp) = services.lsp.take() {
                            lsp.shutdown();
                        }
                        if let Some(mut externals) = services.externals.take() {
                            externals.shutdown();
                        }
                        return Ok(Some(0));
                    }
                    DispatchOutcome::CQuit => return Ok(Some(1)),
                    DispatchOutcome::Suspend => {
                        #[cfg(unix)]
                        {
                            frontend.suspend_prepare()?;
                            let _ = send_sigtstp();
                            let rearm_res = frontend.resume_rearm();
                            frontend.invalidate_all();
                            rearm_res?;
                            if let Ok((cols, rows)) = frontend.size() {
                                grid.resize(cols, rows);
                                sync_viewport(editor, cols, rows);
                            }
                            render_frame_with_tree(
                                editor,
                                modal,
                                &services.theme,
                                grid,
                                frontend,
                                Some(&*services),
                            )?;
                        }
                        #[cfg(not(unix))]
                        {
                            modal.set_status_message(Some(
                                "suspend unsupported on this platform".to_owned(),
                            ));
                            render_frame_with_tree(
                                editor,
                                modal,
                                &services.theme,
                                grid,
                                frontend,
                                Some(&*services),
                            )?;
                        }
                    }
                    DispatchOutcome::OpenMessages => open_messages(editor, modal, grid),
                    DispatchOutcome::OpenHelp(topic) => {
                        open_help_topic(topic.as_deref(), editor, modal, services.tree_float);
                        if viewports_need_sync(editor, grid.width(), grid.height()) {
                            sync_viewport(editor, grid.width(), grid.height());
                        }
                    }
                    DispatchOutcome::Custom(cmd_id)
                        if lsp::refactor::is_refactor_command(cmd_id.as_str()) =>
                    {
                        let message = lsp::refactor::run_command(
                            cmd_id.as_str(),
                            editor,
                            modal,
                            services.lsp.as_mut(),
                        );
                        if let Some(message) = message {
                            modal.set_status_message(Some(message));
                        }
                    }
                    DispatchOutcome::Custom(cmd_id)
                        if cmd_id.as_str() == lsp::format::FORMAT_COMMAND =>
                    {
                        let message = match services.lsp.as_mut() {
                            Some(lsp) => lsp.format(editor),
                            None => {
                                Some("Language servers are turned off (lsp = false)".to_owned())
                            }
                        };
                        if let Some(message) = message {
                            modal.set_status_message(Some(message));
                        }
                    }
                    DispatchOutcome::Custom(cmd_id)
                        if lsp::nav::kind_of_command(cmd_id.as_str()).is_some() =>
                    {
                        if let Some(kind) = lsp::nav::kind_of_command(cmd_id.as_str())
                            && !lsp::nav::close_signature(editor, kind)
                        {
                            let message = match services.lsp.as_mut() {
                                Some(lsp) => lsp.request(editor, kind),
                                None => {
                                    Some("Language servers are turned off (lsp = false)".to_owned())
                                }
                            };
                            if let Some(message) = message {
                                modal.set_status_message(Some(message));
                            }
                        }
                    }
                    DispatchOutcome::Custom(cmd_id)
                        if external_plugins::is_map_command(cmd_id.as_str())
                            || external_plugins::is_chat_command(cmd_id.as_str())
                            || external_plugins::is_home_command(cmd_id.as_str()) =>
                    {
                        if cmd_id.as_str() == external_plugins::CLEAR_MARKS {
                            modal.clear_search_highlight(editor);
                        }
                        let message = super::pending::command(cmd_id.as_str(), editor, services);
                        if message.is_some() {
                            modal.set_status_message(message);
                        }
                    }
                    DispatchOutcome::Custom(cmd_id)
                        if external_plugins::is_review_command(cmd_id.as_str()) =>
                    {
                        super::review::run_command(cmd_id.as_str(), editor, modal, services);
                    }
                    DispatchOutcome::Custom(cmd_id)
                        if external_plugins::split_command_id(cmd_id.as_str()).is_some() =>
                    {
                        let args = modal.take_custom_args();
                        let ran = services
                            .externals
                            .as_mut()
                            .is_some_and(|ext| ext.run_command(&cmd_id, args));
                        if !ran {
                            modal.set_status_message(Some(format!(
                                "Plugin command {} is not available",
                                cmd_id.as_str()
                            )));
                        }
                    }
                    DispatchOutcome::Custom(cmd_id) => {
                        let term = (grid.width(), grid.height());
                        sync_tab_root(editor, services);
                        if let Some(requests) = services.plugins.dispatch_command(
                            &cmd_id,
                            editor,
                            modal.registry(),
                            term,
                        ) {
                            apply_host_requests(requests, editor, modal, config, grid, services);
                        }
                        if viewports_need_sync(editor, grid.width(), grid.height()) {
                            sync_viewport(editor, grid.width(), grid.height());
                        }
                    }
                    DispatchOutcome::Continue
                    | DispatchOutcome::ToggleWrap(_)
                    | DispatchOutcome::FocusWindow(_) => {
                        if viewports_need_sync(editor, grid.width(), grid.height()) {
                            sync_viewport(editor, grid.width(), grid.height());
                        }
                    }
                }
            }
            Err(err) => {
                // ModalEngine records the error message on its status_message field.
                tracing::debug!(error = %err, "action returned modal error");
            }
        }
    }
    Ok(None)
}

pub(crate) fn open_help_topic(
    query: Option<&str>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    tree_float: Option<FloatId>,
) {
    if query.is_some_and(|q| {
        matches!(
            q.trim().to_ascii_lowercase().as_str(),
            "keymaps" | "mappings" | "keys-effective"
        )
    }) {
        let text = keymaps::describe(modal.registry(), tree_float);
        open_help_buffer(&text, "Effective keymaps (keymaps)", editor, modal);
        return;
    }
    let target = match help::resolve_help(query) {
        Ok(t) => t,
        Err(err_msg) => {
            modal.set_status_message(Some(err_msg));
            return;
        }
    };

    let topic = target.topic;
    open_help_buffer(
        topic.markdown,
        &format!("{} ({})", topic.title, topic.name),
        editor,
        modal,
    );
    if target.line > 0 {
        editor.set_cursor(CharIdx(target.char_offset()));
    }
}

/// Shows `text` in the help window (a read-only `help` buffer in a split).
pub(crate) fn open_help_buffer(
    text: &str,
    title: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
) {
    super::read_only_view::open(text, "help", editor);
    modal.set_status_message(Some(format!("Help: {title}")));
}

pub(crate) fn apply_host_requests(
    requests: Vec<HostRequest>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) {
    for request in requests {
        match request {
            HostRequest::OpenFile(path) => match editor.open_file(&path) {
                Ok(_) => {
                    sync_buffer_services(editor, modal, services, config, false);
                    if viewports_need_sync(editor, grid.width(), grid.height()) {
                        sync_viewport(editor, grid.width(), grid.height());
                    }
                }
                Err(err) => modal.set_status_message(Some(err.to_string())),
            },
            HostRequest::OpenFileAt { path, row, col } => match editor.open_file(&path) {
                Ok(_) => {
                    let pos = editor
                        .active_buffer()
                        .point_to_char(ruvi_core::coords::BufferPoint::new(BufferRow(row), col));
                    editor.set_cursor(pos);
                    sync_buffer_services(editor, modal, services, config, false);
                    if viewports_need_sync(editor, grid.width(), grid.height()) {
                        sync_viewport(editor, grid.width(), grid.height());
                    }
                }
                Err(err) => modal.set_status_message(Some(err.to_string())),
            },
            HostRequest::OpenPending { tab, block } => {
                super::pending::go_to(tab, block, editor, grid, services);
                sync_buffer_services(editor, modal, services, config, false);
            }
            HostRequest::RevealInTree(path) => {
                if config.file_tree {
                    services.plugins.load(file_tree::PLUGIN_NAME);
                    if let Some(tree) = services.plugins.get_mut::<FileTree>() {
                        let root = services.externals.as_ref();
                        tree.follow_tab_root(root.and_then(|ext| ext.active_tab_root(editor)));
                        tree.reveal(&path);
                    }
                } else {
                    modal.set_status_message(Some("The file tree is turned off".to_owned()));
                }
            }
            HostRequest::Yank(text) => {
                editor.yank_to_register(
                    None,
                    RegisterEntry {
                        text,
                        kind: RegisterKind::Charwise,
                        block_width: None,
                    },
                );
                // A path yanked by a plugin is not a `TextYankPost`.
                let _ = editor.take_yank_event();
            }
            HostRequest::Message(msg) => modal.set_status_message(Some(msg)),
            HostRequest::PathRenamed { old_path, new_path } => {
                editor.rename_open_buffer_path(&old_path, &new_path);
                if let Some(ref mut w) = services.watcher {
                    let _ = w.unwatch_buffer_file(&old_path);
                    let _ = w.watch_buffer_file(&new_path);
                }
                sync_buffer_services(editor, modal, services, config, false);
                crate::app::buffers::invalidate_picker_paths(services, &[&old_path, &new_path]);
                services
                    .plugin_events
                    .push(PluginEvent::FileDidRename { old_path, new_path });
            }
            HostRequest::PathRemoved(path) => {
                if let Some(ref mut w) = services.watcher {
                    let _ = w.unwatch_buffer_file(&path);
                }
                crate::app::buffers::invalidate_picker_paths(services, &[&path]);
            }
        }
    }
}

/// Queues a [`PluginEvent::KeyHints`] when what can follow the typed keys
/// changed. Entering charwise Visual shows its motions until the next key,
/// like which-key.
pub(crate) fn note_key_hints(last_mode: Mode, modal: &ModalEngine, services: &mut RuntimeServices) {
    if !services.plugins.wants(EventKind::KeyHints) {
        return;
    }
    let entered_visual = !matches!(last_mode, Mode::Visual(_));
    let hints = modal.key_hints().or_else(|| {
        entered_visual
            .then(|| modal.visual_motion_hints())
            .flatten()
    });
    if hints != services.key_hints {
        services.key_hints.clone_from(&hints);
        services.plugin_events.push(PluginEvent::KeyHints(hints));
    }
}

/// Queues `InsertEnter` / `InsertLeave` when the mode crossed Insert since
/// the last call.
pub(crate) fn note_mode_change(
    last_mode: &mut Mode,
    modal: &ModalEngine,
    services: &mut RuntimeServices,
) {
    let mode = modal.mode();
    let (was_insert, is_insert) = (*last_mode == Mode::Insert, mode == Mode::Insert);
    if !was_insert && is_insert {
        services.plugin_events.push(PluginEvent::InsertEnter);
    } else if was_insert && !is_insert {
        services.plugin_events.push(PluginEvent::InsertLeave);
    }
    *last_mode = mode;
}

/// Delivers queued lifecycle events (and any they cause) to the plugins.
/// Returns `true` when there were any.
pub(crate) fn flush_plugin_events(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) -> bool {
    if let Some(yank) = editor.take_yank_event() {
        services.plugin_events.push(PluginEvent::TextYankPost(yank));
    }
    let had_events = !services.plugin_events.is_empty();
    // Requests can queue more events; stop runaway chains.
    for _ in 0..MAX_PLUGIN_EVENT_ROUNDS {
        if services.plugin_events.is_empty() {
            return had_events;
        }
        let events = std::mem::take(&mut services.plugin_events);
        let term = (grid.width(), grid.height());
        for event in events {
            if let Some(externals) = services.externals.as_mut() {
                externals.on_event(&event);
            }
            let requests = services
                .plugins
                .emit(&event, editor, modal.registry(), term);
            apply_host_requests(requests, editor, modal, config, grid, services);
        }
    }
    tracing::warn!("plugin events kept cascading; dropping the rest");
    services.plugin_events.clear();
    had_events
}

/// Tells the built-in features (file tree, picker) the root of the active
/// tab when a plugin opened it on its own root (`tab/open`).
fn sync_tab_root(editor: &EditorState, services: &mut RuntimeServices) {
    let root = services
        .externals
        .as_ref()
        .and_then(|ext| ext.active_tab_root(editor));
    services.plugins.set_tab_root(root);
}

/// Whether `action` is going to write the active buffer (`:w`, `:wq`, `:x`, `ZZ`).
fn writes_active_buffer(action: &Action, modal: &ModalEngine) -> bool {
    use ruvi_modal::ExCommand;
    let writes = |command: &ExCommand| {
        matches!(
            command,
            ExCommand::Write(_)
                | ExCommand::ForceWrite(_)
                | ExCommand::WriteQuit
                | ExCommand::ForceWriteQuit
                | ExCommand::Exit
                | ExCommand::ForceExit
        )
    };
    match action {
        Action::Write(_) | Action::WriteQuit => true,
        Action::RunEx(command) => writes(command),
        Action::SubmitCommand => modal
            .cmdline_snapshot()
            .filter(|line| line.prompt == ':')
            .and_then(|line| ruvi_modal::parse_ex_command(&line.text).ok())
            .is_some_and(|command| writes(&command)),
        _ => false,
    }
}

/// Format on save: lets the language server format the active buffer just
/// before it is written (`[format]`, decision: a pre-write step in the app,
/// so plugins can hook the same point later).
fn format_before_write(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    let Some(lsp) = services.lsp.as_mut() else {
        return;
    };
    let buf = editor.active_buffer();
    let Some(path) = buf.path() else {
        return;
    };
    let filetype = buf
        .filetype()
        .map(str::to_owned)
        .or_else(|| ruvi_core::statusline::guess_filetype(path));
    if !lsp::format::formats_on_save(&config.format, filetype.as_deref()) {
        return;
    }
    if let Some(message) = lsp.format_before_write(editor, &config.format) {
        modal.set_status_message(Some(message));
    }
}
