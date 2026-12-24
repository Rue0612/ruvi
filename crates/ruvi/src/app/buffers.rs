//! Keeping per-buffer services in step with the editor: syncing open
//! buffers, saving, file watcher events and saving state on exit.

use crate::*;

pub(crate) fn sync_buffer_services(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
    config: &RuviConfig,
    can_show_recovery_notice: bool,
) {
    let active_bid = editor.active_buffer_id();
    let current_ids: BTreeMap<BufferId, Option<PathBuf>> = editor
        .buffer_ids()
        .filter_map(|id| editor.buffer(id).map(|b| (id, b.path().cloned())))
        .collect();

    let removed_paths: Vec<PathBuf> = services
        .known_buffers
        .iter()
        .filter(|(id, _)| !current_ids.contains_key(id))
        .filter_map(|(_, p)| p.clone())
        .collect();

    for old_path in removed_paths {
        let still_open = current_ids.values().any(|p| p.as_ref() == Some(&old_path));
        if !still_open && let Some(ref mut w) = services.watcher {
            let _ = w.unwatch_buffer_file(&old_path);
        }
    }

    for (&bid, maybe_path) in &current_ids {
        // A new buffer starts with the config.toml indent; `:set` changes it
        // for this session only, and `.editorconfig`/guess-indent run below.
        if !services.known_buffers.contains_key(&bid)
            && let Some(buf) = editor.buffer_mut(bid)
        {
            config.apply_indent_defaults(buf.options_mut());
        }
        let prev_path = services.known_buffers.get(&bid).cloned().flatten();
        let Some(ref path) = *maybe_path else {
            continue;
        };
        if !services.known_buffers.contains_key(&bid) {
            if let Some(externals) = services.externals.as_mut() {
                externals.file_opened(path);
            }
            services.plugin_events.push(PluginEvent::BufReadPost {
                buffer: bid,
                path: path.clone(),
            });
        }

        if prev_path.as_ref() != Some(path) {
            if let Some(ref mut w) = services.watcher {
                if let Some(ref old) = prev_path {
                    let _ = w.unwatch_buffer_file(old);
                }
                let _ = w.watch_buffer_file(path);
            }

            if services.ec_applied.insert(bid) {
                apply_file_indent(editor, config, bid, active_bid, path);
            }

            if config.undofile
                && let Some(ref pp) = services.persistence
                && let Some(buf) = editor.buffer_mut(bid)
                && buf.undo_depth() == 0
                && !buf.is_dirty()
            {
                let _ = load_undo_file(&pp.undo_dir, path, buf);
            }

            if can_show_recovery_notice
                && bid == active_bid
                && modal.status_message().is_none()
                && let Some(ref pp) = services.persistence
                && let Some(buf) = editor.buffer(bid)
                && let Ok(Some((rec, RecoveryLiveness::Stale))) =
                    read_recovery_snapshot(&pp.recovery_dir, path)
                && rec.modified
                && rec.base_sha256 == rope_sha256(buf.rope())
            {
                modal.set_status_message(Some(format!(
                    "Recovery snapshot exists for {}",
                    path.display()
                )));
            }

            services
                .persistent_state
                .record_mru(normalize_watch_path(path));
        }
    }

    services.known_buffers = current_ids;
}

/// Applies `.editorconfig`, then guess-indent, to a buffer opened from `path`
/// (once per buffer). Both win over the config.toml indent defaults.
fn apply_file_indent(
    editor: &mut EditorState,
    config: &RuviConfig,
    bid: BufferId,
    active_bid: BufferId,
    path: &std::path::Path,
) {
    let ec = resolve_editorconfig(path).ok();
    // Like guess-indent.nvim: `.editorconfig` indentation wins.
    let ec_sets_indent = ec.as_ref().is_some_and(|ec| {
        ec.indent_style.is_some() || ec.indent_size.is_some() || ec.tab_width.is_some()
    });
    let mut win_opts = if bid == active_bid {
        editor.active_window().options.clone()
    } else {
        config.to_window_options()
    };
    if let Some(buf) = editor.buffer_mut(bid) {
        if let Some(ec) = &ec {
            apply_editorconfig(ec, &mut win_opts, buf);
        }
        if config.guess_indent && !ec_sets_indent {
            let filetype = buf
                .filetype()
                .map(str::to_owned)
                .or_else(|| ruvi_core::statusline::guess_filetype(path))
                .unwrap_or_default();
            if let Some(guess) = guess_buffer_indent(buf, &filetype) {
                apply_guessed_indent(guess, &mut win_opts, buf);
            }
        }
    }
    if bid == active_bid {
        editor.set_window_options(win_opts);
    }
}

pub(crate) fn on_buffer_saved(
    bid: BufferId,
    editor: &EditorState,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) {
    let Some(buf) = editor.buffer(bid) else {
        return;
    };
    let Some(path) = buf.path() else {
        return;
    };

    if let Some(ref mut w) = services.watcher {
        w.suppress_self_save(path, DEFAULT_SELF_SAVE_SUPPRESS);
        let _ = w.watch_buffer_file(path);
    }

    if config.undofile
        && let Some(ref pp) = services.persistence
    {
        let _ = save_undo_file(&pp.undo_dir, path, buf);
    }
    if let Some(ref pp) = services.persistence {
        let _ = remove_recovery_snapshot(&pp.recovery_dir, path);
    }

    services.plugin_events.push(PluginEvent::BufWritePost {
        buffer: bid,
        path: path.clone(),
    });
    invalidate_picker_paths(services, &[path]);
    if let Some(lsp) = services.lsp.as_mut() {
        lsp.saved(editor, bid);
    }

    let norm = normalize_watch_path(path);
    services.persistent_state.record_mru(norm.clone());
    if bid == editor.active_buffer_id() {
        let (row, byte_col) = editor.cursor_row_byte_col();
        services
            .persistent_state
            .set_last_cursor(&norm, row.0, byte_col);
    }
}

pub(crate) fn persist_state_on_exit(
    editor: &EditorState,
    modal: &ModalEngine,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) {
    let Some(ref pp) = services.persistence else {
        return;
    };

    let active_bid = editor.active_buffer_id();
    for bid in editor.buffer_ids() {
        let Some(buf) = editor.buffer(bid) else {
            continue;
        };
        let Some(path) = buf.path() else {
            continue;
        };
        if !buf.is_dirty() {
            if config.undofile {
                let _ = save_undo_file(&pp.undo_dir, path, buf);
            }
            let _ = remove_recovery_snapshot(&pp.recovery_dir, path);
        }
        let norm = normalize_watch_path(path);
        services.persistent_state.record_mru(norm.clone());
        if bid == active_bid {
            let (row, byte_col) = editor.cursor_row_byte_col();
            services
                .persistent_state
                .set_last_cursor(&norm, row.0, byte_col);
        }
    }

    for cmd in modal.command_history() {
        services.persistent_state.push_command_history(cmd.clone());
    }
    for pat in modal.search_history() {
        services.persistent_state.push_search_history(pat.clone());
    }
    for (name, gm) in editor.iter_global_marks() {
        if let Some(ref p) = gm.path {
            services.persistent_state.set_global_mark(
                name,
                PersistedGlobalMark {
                    path: normalize_watch_path(p),
                    row: gm.row.0,
                    byte_col: gm.byte_col,
                },
            );
        }
    }

    let _ = services.persistent_state.save(&pp.state_file);
}

pub(crate) fn process_watcher_events(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &mut RuviConfig,
    frontend: &mut CrosstermFrontend,
    services: &mut RuntimeServices,
) -> bool {
    let Some(ref mut watcher) = services.watcher else {
        return false;
    };
    let now = Instant::now();
    let events = watcher.poll_events(now);
    if events.is_empty() {
        return false;
    }

    let mut changed = false;
    for ev in events {
        invalidate_picker_for_watch_event(services, &ev);
        match ev {
            WatchEvent::ThemeChanged(_) => {
                if let Some(ref xp) = services.xdg_paths {
                    let warning;
                    (services.theme, warning) = load_theme_or_default(
                        &config.theme,
                        &xp.themes_dir(),
                        config.transparent_background,
                    );
                    if warning.is_some() {
                        modal.set_status_message(warning);
                    }
                    services.plugin_events.push(PluginEvent::ColorScheme);
                    frontend.invalidate_all();
                    changed = true;
                }
            }
            WatchEvent::ConfigChanged(_) => {
                changed |=
                    crate::app::reload::reload_config(config, editor, modal, frontend, services);
            }
            WatchEvent::BufferFileChanged(changed_path) => {
                let matching_ids: Vec<BufferId> = editor
                    .buffer_ids()
                    .filter(|&bid| {
                        editor
                            .buffer(bid)
                            .and_then(|b| b.path())
                            .is_some_and(|p| normalize_watch_path(p) == changed_path)
                    })
                    .collect();

                for bid in matching_ids {
                    let is_dirty = editor.buffer(bid).is_some_and(Buffer::is_dirty);
                    let suppressed = services
                        .watcher
                        .as_ref()
                        .is_some_and(|w| w.is_suppressed(&changed_path, now));
                    match evaluate_external_change(
                        &changed_path,
                        is_dirty,
                        modal.autoread(),
                        suppressed,
                    ) {
                        FileChangeDecision::IgnoreSelfSave => {}
                        FileChangeDecision::Reload => {
                            if editor.reload_buffer_from_disk(bid).is_ok() {
                                modal.set_status_message(Some(format!(
                                    "Reloaded {}",
                                    changed_path.display()
                                )));
                                changed = true;
                            }
                        }
                        FileChangeDecision::WarnDirty(msg) => {
                            modal.set_status_message(Some(msg));
                            changed = true;
                        }
                    }
                }
            }
            WatchEvent::BufferFileRemoved(removed_path) => {
                let has_open = editor.buffer_ids().any(|bid| {
                    editor
                        .buffer(bid)
                        .and_then(|b| b.path())
                        .is_some_and(|p| normalize_watch_path(p) == removed_path)
                });
                if has_open {
                    modal.set_status_message(Some(format!(
                        "WARN: {} changed/removed on disk",
                        removed_path.display()
                    )));
                    changed = true;
                }
            }
            WatchEvent::GitStateChanged(path) => {
                if path.file_name().is_some_and(|n| n == "HEAD") {
                    let head = path.parent().and_then(read_git_head);
                    if editor.statusline_settings().git_head != head {
                        editor.set_git_head(head);
                        changed = true;
                    }
                }
            }
        }
    }

    changed
}

/// Marks cached picker indices covering `paths` as stale without lazily loading the picker.
pub(crate) fn invalidate_picker_paths(services: &mut RuntimeServices, paths: &[&std::path::Path]) {
    if let Some(picker) = services
        .plugins
        .get_mut::<crate::features::picker::Picker>()
    {
        for path in paths {
            picker.invalidate_path(path);
        }
    }
}

fn invalidate_picker_for_watch_event(services: &mut RuntimeServices, event: &WatchEvent) {
    match event {
        WatchEvent::BufferFileChanged(path) | WatchEvent::BufferFileRemoved(path) => {
            invalidate_picker_paths(services, &[path]);
        }
        WatchEvent::GitStateChanged(_) => {
            if let Some(picker) = services
                .plugins
                .get_mut::<crate::features::picker::Picker>()
            {
                picker.invalidate_all();
            }
        }
        WatchEvent::ThemeChanged(_) | WatchEvent::ConfigChanged(_) => {}
    }
}
