//! Carrying out what the modal engine and the built-in features ask for:
//! actions, help topics, host requests and plugin events.

use super::pending_save::{Step, run_action, run_queued};
use super::read_only_view::{open_help_topic, open_messages};
use super::services::finish_open_file;
use crate::*;
use ruvi_modal::ex_run::{PROGRAM_OUTPUT_COMMAND, PROGRAM_START_COMMAND};
use ruvi_protocols::lsp::will_rename::PathRename;

pub(crate) fn execute_actions(
    actions: Vec<Action>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut TerminalFrontend,
    services: &mut RuntimeServices,
) -> Result<Option<i32>, UiError> {
    for action in actions {
        let front = Some(&mut *frontend);
        let mut step = run_action(action, editor, modal, config, grid, front, services)?;
        if step == Step::Next {
            let front = Some(&mut *frontend);
            step = run_queued(editor, modal, config, grid, front, services)?.unwrap_or(step);
        }
        match step {
            Step::Next => {}
            Step::Stop => break,
            Step::Exit(code) => return Ok(Some(code)),
        }
    }
    Ok(None)
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn execute_single_action(
    action: Action,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: Option<&mut TerminalFrontend>,
    services: &mut RuntimeServices,
) -> Result<Option<i32>, UiError> {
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
    // Also after an error: `:wa` saves the others before it reports one.
    if could_save && !matches!(executed, Ok(DispatchOutcome::CQuit)) {
        let written = executed.is_ok()
            && modal
                .status_message()
                .is_some_and(|m| m.ends_with("written"));
        super::overwrite::note_saved(&dirty_before, written, editor, services, config);
    }
    super::overwrite::ask(editor, modal, services);
    super::save_question::ask(editor, modal, services);
    match executed {
        Ok(outcome) => {
            sync_buffer_services(editor, modal, services, config);

            match outcome {
                DispatchOutcome::Quit => {
                    services.recovery.finish();
                    super::end_request::shut_down(editor, modal, services, config);
                    return Ok(Some(0));
                }
                DispatchOutcome::CQuit => {
                    services.recovery.finish();
                    return Ok(Some(1));
                }
                DispatchOutcome::Suspend => {
                    #[cfg(unix)]
                    if let Some(frontend) = frontend {
                        frontend.suspend_prepare()?;
                        let _ = send_sigtstp();
                        let rearm_res = frontend.resume_rearm();
                        frontend.invalidate_all();
                        rearm_res?;
                        if let Ok((cols, rows)) = frontend.size() {
                            grid.resize(cols, rows);
                            sync_viewport(editor, cols, rows);
                            app::services::notify_resize(services, cols, rows);
                        }
                        render_frame_with_tree(
                            editor,
                            modal,
                            services.theme.current(),
                            grid,
                            frontend,
                            Some(&*services),
                        )?;
                    }
                    #[cfg(not(unix))]
                    if let Some(frontend) = frontend {
                        modal.set_status_message(Some(
                            "suspend unsupported on this platform".to_owned(),
                        ));
                        render_frame_with_tree(
                            editor,
                            modal,
                            services.theme.current(),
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
                DispatchOutcome::Custom(cmd_id) if cmd_id.as_str() == PROGRAM_START_COMMAND => {
                    super::programs::start(modal, services);
                }
                DispatchOutcome::Custom(cmd_id) if cmd_id.as_str() == PROGRAM_OUTPUT_COMMAND => {
                    super::programs::show_output(editor, modal, grid);
                }
                DispatchOutcome::Custom(cmd_id)
                    if super::change_dir::is_command(cmd_id.as_str()) =>
                {
                    super::change_dir::run_command(cmd_id.as_str(), editor, modal);
                }
                DispatchOutcome::Custom(cmd_id) if super::web_page::is_command(cmd_id.as_str()) => {
                    super::web_page::ask(cmd_id.as_str(), editor, modal, services);
                }
                DispatchOutcome::Custom(cmd_id)
                    if super::lifecycle::is_lifecycle_command(cmd_id.as_str()) =>
                {
                    super::lifecycle::run_command(cmd_id.as_str(), editor, modal, grid, services);
                }
                DispatchOutcome::Custom(cmd_id)
                    if lsp::refactor::is_refactor_command(cmd_id.as_str()) =>
                {
                    let message = lsp::refactor::run_command(
                        cmd_id.as_str(),
                        editor,
                        modal,
                        services.lsp.as_mut(),
                        &mut services.plugins,
                    );
                    if let Some(message) = message {
                        modal.set_status_message(Some(message));
                    }
                }
                DispatchOutcome::Custom(cmd_id)
                    if cmd_id.as_str() == lsp::hints::TOGGLE_COMMAND =>
                {
                    let message = if services.lsp.is_none() {
                        lsp::nav::TURNED_OFF
                    } else if editor.toggle_inlay_hints() {
                        "Inlay hints on"
                    } else {
                        "Inlay hints off"
                    };
                    modal.set_status_message(Some(message.to_owned()));
                    if let Some(lsp) = services.lsp.as_mut() {
                        lsp.sync(editor, false);
                    }
                }
                DispatchOutcome::Custom(cmd_id)
                    if cmd_id.as_str() == lsp::format::FORMAT_COMMAND =>
                {
                    let message = match services.lsp.as_mut() {
                        Some(lsp) => lsp.format(editor),
                        None => Some(lsp::nav::TURNED_OFF.to_owned()),
                    };
                    if let Some(message) = message {
                        modal.set_status_message(Some(message));
                    }
                }
                DispatchOutcome::Custom(cmd_id)
                    if lsp::nav::kind_of_command(cmd_id.as_str()).is_some() =>
                {
                    if let Some(kind) = lsp::nav::kind_of_command(cmd_id.as_str()) {
                        let message = match services.lsp.as_mut() {
                            Some(lsp) => lsp.request(editor, kind),
                            None => Some(lsp::nav::TURNED_OFF.to_owned()),
                        };
                        if let Some(message) = message {
                            modal.set_status_message(Some(message));
                        }
                    }
                }
                DispatchOutcome::Custom(cmd_id)
                    if external_plugins::is_map_command(cmd_id.as_str())
                        || external_plugins::is_chat_command(cmd_id.as_str())
                        || external_plugins::is_home_command(cmd_id.as_str())
                        || external_plugins::is_pull_list_command(cmd_id.as_str()) =>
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
                    super::review::run_command(cmd_id.as_str(), editor, modal, services, config);
                }
                DispatchOutcome::Custom(cmd_id)
                    if super::pull_read::is_command(cmd_id.as_str()) =>
                {
                    super::pull_read::run_command(editor, modal, services);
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
                        modal.show_error(format!(
                            "Plugin command {} is not available",
                            cmd_id.as_str()
                        ));
                    }
                }
                DispatchOutcome::Custom(cmd_id)
                    if super::recent::is_list_command(cmd_id.as_str()) =>
                {
                    let message = super::recent::open_list(editor, services, config);
                    if let Some(message) = message {
                        modal.set_status_message(Some(message.to_owned()));
                    }
                }
                DispatchOutcome::Custom(cmd_id)
                    if super::git_changes::is_command(cmd_id.as_str()) =>
                {
                    super::git_changes::run_command(
                        cmd_id.as_str(),
                        config.git_signs.enabled,
                        editor,
                        modal,
                        &mut services.git_signs,
                    );
                }
                DispatchOutcome::Custom(cmd_id) if debugger::is_command(cmd_id.as_str()) => {
                    debugger::run_command(cmd_id.as_str(), editor, modal, &mut services.plugins);
                }
                DispatchOutcome::Custom(cmd_id)
                    if super::search_lists::is_command(cmd_id.as_str()) =>
                {
                    let id = cmd_id.as_str();
                    super::search_lists::open(id, editor, modal, config, grid, services);
                }
                DispatchOutcome::Custom(cmd_id)
                    if super::open_list::is_command(cmd_id.as_str()) =>
                {
                    super::open_list::open(editor, services);
                }
                DispatchOutcome::Custom(id) if id.as_str() == super::context_menu::OPEN => {
                    let screen = (grid.width(), grid.height());
                    super::context_menu::open_by_key(editor, modal, screen, services);
                }
                DispatchOutcome::Custom(cmd_id) => {
                    let term = (grid.width(), grid.height());
                    sync_tab_root(editor, services);
                    if let Some(requests) =
                        services
                            .plugins
                            .dispatch_command(&cmd_id, editor, modal.registry(), term)
                    {
                        apply_host_requests(requests, editor, modal, config, grid, services);
                    }
                    if viewports_need_sync(editor, grid.width(), grid.height()) {
                        sync_viewport(editor, grid.width(), grid.height());
                    }
                }
                DispatchOutcome::Continue
                | DispatchOutcome::ToggleWrap(_)
                | DispatchOutcome::FocusWindow(_) => {
                    super::side_panel::enter(editor, services);
                    if viewports_need_sync(editor, grid.width(), grid.height()) {
                        sync_viewport(editor, grid.width(), grid.height());
                    }
                }
            }
        }
        Err(err) => {
            // ModalEngine records the error message on its status_message field.
            log::debug!("action returned modal error: {err}");
        }
    }
    Ok(None)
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
                Ok(_) => finish_open_file(editor, modal, config, grid, services),
                Err(err) => modal.show_error(err.to_string()),
            },
            HostRequest::GoToTab(tab) => {
                if editor.switch_tab(tab) {
                    modal.exit_visual_on_focus_change();
                    finish_open_file(editor, modal, config, grid, services);
                }
            }
            HostRequest::CloseTab { tab, save } => {
                super::open_list::close(tab, save, editor, modal, config, grid, services);
            }
            HostRequest::OpenFileAt { path, row, col } => match editor.open_file(&path) {
                Ok(_) => {
                    let pos = editor
                        .active_buffer()
                        .point_to_char(ruvi_core::coords::BufferPoint::new(BufferRow(row), col));
                    editor.set_cursor(pos);
                    finish_open_file(editor, modal, config, grid, services);
                }
                Err(err) => modal.show_error(err.to_string()),
            },
            HostRequest::OpenPending { target, map } => {
                super::pending::go_to(&target, map, editor, grid, services);
                sync_buffer_services(editor, modal, services, config);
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
            HostRequest::SetBreakpoint {
                buffer,
                row,
                breakpoint,
            } => editor.set_breakpoint(buffer, row, Some(breakpoint)),
            HostRequest::Copy(text) => {
                let done = services.copier.copy(text);
                modal.set_status_message(Some(done));
            }
            HostRequest::Message(msg) => modal.set_status_message(Some(msg)),
            chosen @ (HostRequest::GoToLine { .. }
            | HostRequest::Help(_)
            | HostRequest::CommandLine(_)
            | HostRequest::UseTheme(_)
            | HostRequest::Run(_)) => {
                super::search_lists::accept(chosen, editor, modal, config, grid, services);
            }
            HostRequest::RenamePath { old_path, new_path } => {
                let rename = PathRename {
                    old: old_path,
                    new: new_path,
                };
                super::path_rename::ask(&rename, editor, modal, config, services);
            }
            HostRequest::PathRenamed { old_path, new_path } => {
                let moved = PathRename {
                    old: old_path,
                    new: new_path,
                };
                super::path_rename::follow(moved, editor, modal, config, services);
            }
            HostRequest::PathRemoved(path) => {
                if let Some(ref mut w) = services.watcher {
                    let _ = w.unwatch_buffer_file(&path);
                }
                super::tree::forget_problems(services, &path);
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
    log::warn!("plugin events kept cascading; dropping the rest");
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
