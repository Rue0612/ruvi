//! Services that start after the first frame (LSP, external plugins,
//! package sync, ...) and the ticks the event loop gives them.

use crate::app::buffers::{git_signs_worker, redraw_wake};
use crate::*;
pub(crate) fn grammar_registry(paths: &XdgPaths, config: &RuviConfig) -> Arc<GrammarRegistry> {
    Arc::new(
        GrammarRegistry::new(Some(paths.grammars_dir()))
            .with_disabled(config.treesitter.disabled.iter().cloned()),
    )
}

/// Sends buffer changes to the language servers, updates the shared progress
/// window and shows a pending trust dialog (only in Normal mode and when no
/// other prompt or dialog is open). Returns `true` when the screen needs a redraw.
pub(crate) fn lsp_tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> bool {
    let now = Instant::now();
    let mut redraw = false;
    if let Some(lsp) = services.lsp.as_mut() {
        let typing = modal.mode() == Mode::Insert;
        redraw |= lsp.sync(editor, typing);
        redraw |= lsp.colors_tick(editor, config.server_looks.server_colors, typing, now);
        redraw |= lsp.accept_tick(editor, modal, now);
        redraw |= lsp.update_snippets(editor, modal);
        redraw |= lsp.completion_tick(editor, &config.completion, typing);
        redraw |= lsp.signature_tick(editor, modal, config.completion.signature);
        let delay = config
            .highlight_word
            .then(|| Duration::from_millis(config.updatetime));
        redraw |= lsp.word_tick(editor, modal.mode(), delay, now);
        for event in lsp.drain_progress() {
            if config.lsp_progress.enabled {
                services.progress.apply(event, now);
            }
        }
        if let Some(message) = lsp.take_message() {
            modal.set_status_message(Some(message));
            redraw = true;
        }
    }
    redraw |= app::path_rename::tick(editor, modal, config, services);
    redraw |= app::search_lists::show_symbols(editor, modal, services);
    redraw |= app::search_lists::find_symbols(editor, modal, services);
    if app::questions::may_open(editor, modal, services)
        && let Some(dialog) = services
            .lsp
            .as_mut()
            .and_then(lsp::sync::LspSync::take_prompt)
        && services.dialog.open_lsp_trust(editor, dialog)
    {
        services.questions.opened(now);
        redraw = true;
    }
    redraw |= services.progress.update(editor, now);
    redraw |= super::git_changes::sync(config, editor, modal, services);
    redraw |= (services.missing_language).tick(editor, modal, config, services.xdg_paths.as_ref());
    redraw
}

/// What a background job reported: packages changed on disk, or a message.
/// Returns `true` when the screen needs a redraw.
pub(crate) fn background_event(
    event: AppEvent,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> bool {
    match event {
        AppEvent::GrammarsChanged => {
            if let Some(paths) = services.xdg_paths.as_ref() {
                editor.set_grammar_registry(grammar_registry(paths, config));
            }
            true
        }
        AppEvent::ServersChanged => {
            if let Some(lsp) = services.lsp.as_ref() {
                lsp.servers_changed();
            }
            false
        }
        AppEvent::PluginsInstalled(names) => {
            app::late_plugins::plugins_installed(&names, editor, modal, config, services)
        }
        AppEvent::StatusMessage(message) => {
            modal.set_status_message(Some(message));
            true
        }
        AppEvent::ReviewSent(end) => app::review_pull::ended(&end, editor, modal, services, config),
        AppEvent::ReviewManifestsScanned(result) => {
            app::review::manifests_scanned(*result, editor, modal, services, config)
        }
        AppEvent::PullRequest(got) => app::pull_read::arrived(got, editor, modal, config, services),
        AppEvent::Progress(progress_event) if config.lsp_progress.enabled => {
            let now = Instant::now();
            services.progress.apply(progress_event, now);
            services.progress.update(editor, now)
        }
        _ => false,
    }
}

/// Applies a terminal resize to the grid, editor viewport, home plugin, and frontend.
pub(crate) fn apply_resize<F: Frontend>(
    editor: &mut EditorState,
    grid: &mut CellGrid,
    frontend: &mut F,
    services: &mut RuntimeServices,
    cols: u16,
    rows: u16,
) {
    grid.resize(cols, rows);
    sync_viewport(editor, cols, rows);
    notify_resize(services, cols, rows);
    frontend.invalidate_all();
}

/// Updates the terminal size for late-installed and active home plugins.
pub(crate) fn notify_resize(services: &mut RuntimeServices, cols: u16, rows: u16) {
    services.late_plugins.set_term_size(cols, rows);
    if let Some(ext) = services.externals.as_mut() {
        ext.resize_home(cols, rows);
    }
}

/// Shows what the external plugins reported and serves their calls. Returns
/// `true` when the screen needs a redraw.
pub(crate) fn externals_tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let mut redraw = services
        .plugins
        .get_mut::<crate::features::picker::Picker>()
        .is_some_and(|picker| picker.tick(editor, Instant::now()));
    redraw |= services
        .plugins
        .get_mut::<FileTree>()
        .is_some_and(|tree| tree.tick(editor, Instant::now()));
    // Files changed in the background, by a rename or a plugin.
    redraw |= editor.show_hidden_changes();
    // The next letter of the preview tab's word, when it is due.
    redraw |= editor.advance_preview_word(Instant::now());
    modal.follow_active_buffer(editor);
    services.late_plugins.note_work(editor, modal);
    redraw |= services
        .dialog
        .dismiss_unsandboxed_home_if_working(editor, modal);
    let Some(externals) = services.externals.as_mut() else {
        return redraw;
    };
    redraw |= externals.glide_maps(editor, Instant::now());
    let mut update = externals.poll(editor, modal);
    externals.watch(editor, modal);
    // `:` completion of plugin command arguments (`:help plugin-completion`).
    if let Some(query) = modal.take_completion_query()
        && let Some(answer) = externals.request_completion(&query)
    {
        update.completions.push(answer);
    }
    for (query, items) in std::mem::take(&mut update.completions) {
        redraw |= modal.answer_completion(&query, items, editor);
    }
    if !update.ui_calls.is_empty()
        && services.plugins.load(plugin_views::PLUGIN_NAME)
        && let Some(views) = services.plugins.get_mut::<PluginViews>()
    {
        let calls = std::mem::take(&mut update.ui_calls);
        update
            .messages
            .extend(externals.serve_ui(calls, views, modal));
        redraw = true;
    }
    if let Some(views) = services.plugins.get_mut::<PluginViews>() {
        redraw |= externals.flush_views(views);
    }
    redraw |= app::plugin_ui::tick(editor, modal, services);
    redraw |= app::review_direct::tick(editor, modal, services);
    redraw |= app::review::resume(editor, modal, services);
    redraw |= app::pull_text::tick(editor, modal, services);
    if let Some(externals) = services.externals.as_mut() {
        redraw |= app::plugin_ui::announce(externals.plugin_ui_mut(), editor, modal);
    }
    // Every message enters `:messages`; the newest stays on the command line.
    for message in std::mem::take(&mut update.messages) {
        modal.set_status_message(Some(message));
        redraw = true;
    }
    // A plugin asks before it removes anything or changes a plugin.
    if app::questions::may_open(editor, modal, services)
        && let Some(externals) = services.externals.as_mut()
        && let Some(dialog) = externals.take_package_dialog()
        && services.dialog.open_package_confirm(editor, dialog)
    {
        services.questions.opened(Instant::now());
        redraw = true;
    }
    redraw
}

#[expect(
    clippy::too_many_arguments,
    reason = "post-frame-1 service bootstrapper takes each initialized subsystem explicitly"
)]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn init_post_frame1_services(
    parsed_cli: &ParsedCli,
    xdg_paths: Option<XdgPaths>,
    theme: UiTheme,
    config: &RuviConfig,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    wake_tx: mpsc::SyncSender<AppEvent>,
    term_size: (u16, u16),
) -> RuntimeServices {
    let first_start = xdg_paths
        .as_ref()
        .is_some_and(|p| !p.config_file().exists());
    let persistence = xdg_paths
        .as_ref()
        .map(|p| PersistencePaths::from_data_dir(&p.data_dir));
    let mut history = app::history::History::start(
        &config.history,
        xdg_paths.as_ref().map(XdgPaths::config_file).as_deref(),
        persistence.clone(),
    );
    let persistent_state = history.loaded();

    if !persistent_state.command_history.is_empty() {
        modal.set_command_history(persistent_state.command_history.clone());
    }
    if !persistent_state.search_history.is_empty() {
        modal.set_search_history(persistent_state.search_history.clone());
    }
    for (&name, gm) in &persistent_state.global_marks {
        editor.set_global_mark(
            name,
            GlobalMark {
                buffer_id: None,
                path: Some(gm.path.clone()),
                row: BufferRow(gm.row),
                byte_col: gm.byte_col,
            },
        );
    }

    let tree_start = parsed_cli
        .pending_tree_dir
        .clone()
        .or_else(|| parsed_cli.files.first().map(|f| f.path.clone()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    // Whole, so that it stays the same folder after `:cd`.
    let tree_start = std::path::absolute(&tree_start).unwrap_or(tree_start);
    let project_root = if parsed_cli.pending_tree_dir.is_some() {
        tree_start.clone()
    } else {
        detect_project_root(&tree_start)
    };

    history.restore_breakpoints(&project_root, editor);
    let project_git_dir = find_git_dir(&project_root);
    {
        let cwd = std::env::current_dir().ok();
        let mut statusline = editor.statusline_settings().clone();
        statusline.git_head = project_git_dir.as_deref().and_then(read_git_head);
        statusline.git_root = project_git_dir.as_ref().map(|_| project_root.clone());
        statusline.cwd = cwd;
        editor.set_statusline_settings(statusline);
    }

    let mut plugins = PluginHost::new();
    let tree_float_id = editor.alloc_float_id();
    keymaps::register_feature_defaults(
        modal.registry_mut(),
        keymaps::Features {
            file_tree: config.file_tree.then_some(tree_float_id),
            terminal: !config.external_terminal.is_empty(),
        },
    );
    external_plugins::register_review_commands(modal);
    let mut late_plugins = app::late_plugins::PluginLoader::new(project_root.clone(), &wake_tx);
    if parsed_cli.starts_in_shell_dir() {
        late_plugins.named_from_shell_dir();
    }
    late_plugins.set_term_size(term_size.0, term_size.1);
    let (mut externals, mut external_warnings) = match xdg_paths.as_ref() {
        Some(paths) if crate::packages::declares_plugins(config) => {
            late_plugins.load(config, paths)
        }
        _ => (None, Vec::new()),
    };
    let config_reload = app::reload::ConfigReload::new(modal.registry().clone());
    let keymap_warnings = keymaps::apply_user_keymaps(
        modal.registry_mut(),
        &config.keymaps,
        config.file_tree.then_some(tree_float_id),
        &|id| externals.as_ref().is_some_and(|ext| ext.knows_command(id)),
    );
    // Plugin keys come after `[keymaps]`, so they can never replace the
    // user's keys (`:help plugin-keys`).
    if let Some(loaded) = externals.as_ref() {
        external_warnings.extend(loaded.bind(modal));
    }
    for warning in &keymap_warnings {
        log::warn!("{warning}");
    }
    if let Some(first) = keymap_warnings.first() {
        modal.set_status_message(Some(format!(
            "config.toml: {first}{}",
            if keymap_warnings.len() > 1 {
                format!(" (+{} more, see the log)", keymap_warnings.len() - 1)
            } else {
                String::new()
            }
        )));
    }
    if let Some(first) = external_warnings.first() {
        log::warn!("{}", external_warnings.join("; "));
        modal.set_status_message(Some(first.clone()));
    }
    if externals.is_some() {
        plugins.register(plugin_views::plugin_spec(plugin_views::ViewSizes::from(
            &config.plugin_host,
        )));
    }
    app::tree::register(&mut plugins, config, &project_root, tree_float_id, &wake_tx);
    if !config.external_terminal.is_empty() {
        plugins.register(features::external_term::plugin_spec(
            config.external_terminal.clone(),
        ));
    }
    {
        plugins.register(features::picker::plugin_spec(
            project_root.clone(),
            config.have_nerd_font,
            config.picker_layout,
            features::picker::Hooks {
                wake: redraw_wake(wake_tx.clone()),
            },
        ));
    }
    if let Some(paths) = xdg_paths.clone() {
        let (wake_tx, change_tx, progress_tx) = (wake_tx.clone(), wake_tx.clone(), wake_tx.clone());
        plugins.register(features::packages::plugin_spec(
            paths,
            packages::wanted(config),
            config.packages.details,
            features::packages::Hooks {
                wake: Arc::new(move || {
                    let _ = wake_tx.try_send(AppEvent::Redraw);
                }),
                on_changed: Arc::new(move |kind| {
                    let _ = change_tx.try_send(app::package_events::packages_changed_event(kind));
                }),
                on_progress: Arc::new(move |event| {
                    let _ = progress_tx.send(AppEvent::Progress(event));
                }),
            },
        ));
    }
    debugger::register(&mut plugins, xdg_paths.clone(), wake_tx.clone());
    plugins.register(crate::lsp::rename_box::plugin_spec());
    // The menu opens over the debugger's panel, so it comes after.
    plugins.register(app::context_menu::plugin_spec());
    if config.which_key {
        plugins.register(which_key::plugin_spec(config.have_nerd_font));
    }
    if parsed_cli.pending_tree_dir.is_some() && config.file_tree {
        plugins.load(file_tree::PLUGIN_NAME);
        if let Some(tree) = plugins.get_mut::<FileTree>() {
            tree.open(Some(tree_start.clone()));
        }
    }

    let event_tx = wake_tx.clone();
    let git_signs = git_signs_worker(wake_tx.clone());
    let wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = wake_tx.try_send(AppEvent::WatcherWake);
    });
    let mut watcher = FileWatcher::new(DEFAULT_DEBOUNCE, Some(wake_cb)).ok();
    if let Some(ref mut w) = watcher {
        if let Some(ref git_dir) = project_git_dir {
            let _ = w.watch_git_dir(git_dir);
        }
        if let Some(ref xp) = xdg_paths {
            let _ = w.watch_themes_dir(&xp.themes_dir());
            let _ = w.watch_config_file(&xp.config_file());
        }
    }

    let home = app::plugin_ui::home_plugin(config, parsed_cli, editor);
    if let Some(ext) = externals.as_mut() {
        ext.plugin_ui_mut().set_manifest_event_tx(event_tx.clone());
        ext.start_startup_plugins(home, Some(term_size));
    }
    late_plugins.wait_for_home(home, externals.as_ref());

    let recovery_dir = persistence.as_ref().map(|p| p.recovery_dir.clone());
    let mut services = RuntimeServices {
        recovery: app::recovery::Recovery::new(recovery_dir, event_tx.clone()),
        tree_float: config.file_tree.then_some(tree_float_id),
        dialog: app::dialog::DialogState::new(config.approve_key()),
        copier: app::copy::Copier::default(),
        questions: app::questions::Questions::new(config.question_delay(), Instant::now()),
        xdg_paths,
        persistence,
        persistent_state,
        history,
        watcher,
        git_signs,
        plugins,
        externals,
        plugin_events: Vec::new(),
        key_hints: None,
        theme: super::theme_choice::Themes::new(theme),
        known_buffers: BTreeMap::new(),
        ec_applied: BTreeSet::new(),
        last_used: app::recent::LastUsed::default(),
        missing_language: app::missing_language::MissingLanguage::default(),
        lsp: None,
        pending_save: None,
        pull_texts: Vec::new(),
        auto_save: app::auto_save::AutoSave::default(),
        programs: app::programs::ProgramState::default(),
        progress: lsp::progress::ProgressOverlay::new(
            Duration::from_millis(config.lsp_progress.linger_ms),
            Instant::now(),
        ),
        late_plugins,
        config_reload,
        event_tx,
    };

    if let Some(os) = app::unsandboxed_home::should_prompt(
        first_start,
        ruvi_core::sandbox::Unsandboxed::current(),
        parsed_cli,
        editor,
    ) {
        services
            .dialog
            .open_unsandboxed_home(editor, os, app::unsandboxed_home::dialog(os));
        services.questions.opened(Instant::now());
    }

    sync_buffer_services(editor, modal, &mut services, config);

    if parsed_cli.primary_cursor() == (None, None) {
        let active_path = editor.active_buffer().path().cloned();
        if let Some(path) = active_path {
            let norm = normalize_watch_path(&path);
            if let Some(pos) = services.persistent_state.last_cursor(&norm) {
                let target_char =
                    editor
                        .active_buffer()
                        .point_to_char(ruvi_core::coords::BufferPoint::new(
                            BufferRow(pos.row),
                            pos.byte_col,
                        ));
                editor.set_cursor(target_char);
            }
        }
    }

    services
}

pub(crate) fn finish_open_file(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &CellGrid,
    services: &mut RuntimeServices,
) {
    sync_buffer_services(editor, modal, services, config);
    if viewports_need_sync(editor, grid.width(), grid.height()) {
        sync_viewport(editor, grid.width(), grid.height());
    }
    if let Some(warning) = editor.active_buffer().guard_warning() {
        modal.set_status_message(Some(warning));
    }
}

#[cfg(test)]
#[path = "services_tests.rs"]
mod tests;
