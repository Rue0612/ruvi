#![forbid(unsafe_code)]
//! Ruvi terminal text editor binary entrypoint.
//!
//! Wires together [`ruvi_core`], [`ruvi_modal`], [`ruvi_tui`], and
//! [`ruvi_protocols`] behind a synchronous first-frame-first boot path with
//! `AppEvent` burst coalescing, `<C-z>`/`SIGCONT` terminal re-arming, and
//! deferred OS clipboard initialization.

pub mod cli;
pub mod clipboard;
pub mod cmdline_completion;
pub mod config;
pub mod external_plugins;
pub mod file_index;
pub mod grammars;
pub mod grep;
pub mod help;
pub mod keymaps;
pub mod lsp_diagnostics;
pub mod lsp_nav;
pub mod lsp_refactor;
pub mod lsp_sync;
pub mod packages;
pub mod plugin;
pub mod plugin_editor;
pub mod plugin_packages;
pub mod plugin_stream;
pub mod plugins;
pub mod sandbox_exec;
pub mod servers;
pub mod theme;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use compact_str::CompactString;
use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferRow, CharIdx, DisplayCol, VisualRow};
use ruvi_core::editor::FloatId;
use ruvi_core::editor::{
    BufferId, EditorState, GlobalMark, MemoryClipboard, WindowId, WindowState,
};
use ruvi_core::guess_indent::{apply_guessed_indent, guess_buffer_indent};
use ruvi_core::layout::{Rect, SplitAxis};
use ruvi_core::persistence::{
    PersistedGlobalMark, PersistencePaths, PersistentState, RecoveryLiveness, load_undo_file,
    read_recovery_snapshot, remove_recovery_snapshot, rope_sha256, save_undo_file,
};
use ruvi_core::placement::{WindowKind, WindowOpen};
use ruvi_core::project::{
    apply_editorconfig, detect_project_root, find_git_dir, resolve_editorconfig,
};
use ruvi_core::registers::{RegisterEntry, RegisterKind};
use ruvi_core::statusline::{StatuslineSettings, read_git_head};
use ruvi_core::treesitter::GrammarRegistry;
use ruvi_core::watcher::{
    DEFAULT_DEBOUNCE, DEFAULT_SELF_SAVE_SUPPRESS, FileChangeDecision, FileWatcher, WatchEvent,
    evaluate_external_change, normalize_watch_path,
};
use ruvi_modal::{
    Action, DispatchOutcome, KeyCode as ModalKeyCode, KeyHints, KeyModifiers as ModalKeyModifiers,
    KeyPress, ModalEngine, Mode, ScopeContext,
};
use ruvi_tui::tui::{CrosstermFrontend, poll_crossterm_event, send_sigtstp};
use ruvi_tui::ui::{
    CellGrid, Frontend, InputEvent, KeyCode as UiKeyCode, KeyEvent as UiKeyEvent, KeyEventKind,
    KeyModifiers as UiKeyModifiers, MouseButton, MouseEvent, MouseKind, UiError, UiTheme,
    fold_marker_offset, gutter_width, render_snapshot_to_grid, tabline_close_hit, tabline_hit_test,
};

use crate::cli::ParsedCli;
use crate::clipboard::OsClipboard;
use crate::config::{RuviConfig, TrustedRoots, XdgPaths, init_tracing};
use crate::plugin::{EventKind, HostRequest, PluginEvent, PluginHost};
use crate::plugins::plugin_views::{self, PluginViews};
use crate::plugins::{FileTree, WhichKey, file_tree, which_key};
use crate::theme::{builtin_catppuccin_mocha, load_theme_or_default};

const IDLE_POLL_TIMEOUT: Duration = Duration::from_secs(3600);
const MAX_BURST_EVENTS: usize = 256;
const MOUSE_SCROLL_LINES: usize = 3;
/// Rounds of plugin events caused by other plugin events before giving up.
const MAX_PLUGIN_EVENT_ROUNDS: usize = 8;

/// Coalesced host event consumed by Ruvi's synchronous main loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppEvent {
    /// Keyboard, paste, mouse, or focus event from the active [`Frontend`].
    Input(InputEvent),
    /// Terminal or window resize in character cells.
    Resize {
        /// Width in columns.
        cols: u16,
        /// Height in rows.
        rows: u16,
    },
    /// Timer tick (disarmed at `0.0%` idle CPU when no animation/pending key is active).
    Tick,
    /// Explicit full-frame redraw request.
    Redraw,
    /// Filesystem watcher wakeup notification.
    WatcherWake,
    /// Grammar packages were installed in the background; re-detect languages.
    GrammarsChanged,
    /// A language server was installed, updated, removed or rolled back;
    /// attach (or detach) the open files.
    ServersChanged,
    /// A message from a background job, shown on the command line (e.g. a
    /// language server Ruvi cannot install, or the result of `:Agent`).
    StatusMessage(String),
}

fn main() {
    // The sandbox trampoline runs before anything else: it must not parse
    // the program's arguments, read config or touch the terminal.
    let mut args = std::env::args_os().skip(1);
    if args
        .next()
        .is_some_and(|first| first == ruvi_core::sandbox::SANDBOX_EXEC_FLAG)
    {
        std::process::exit(sandbox_exec::run(args));
    }

    // Parse CLI flags (--help / --version) BEFORE checking stdout TTY so
    // `ruvi --help | cat` and `ruvi --version | cat` succeed cleanly.
    let parsed_cli = cli::parse_cli();

    if let Some(command) = &parsed_cli.grammar_command {
        let code = match XdgPaths::resolve() {
            Ok(paths) => {
                let config = RuviConfig::load(&paths);
                grammars::run(
                    command,
                    &paths,
                    &config,
                    &mut std::io::stdout(),
                    &mut std::io::stderr(),
                )
            }
            Err(err) => {
                eprintln!("ruvi: {err}");
                1
            }
        };
        std::process::exit(code);
    }

    if parsed_cli.sync_packages {
        let code = match XdgPaths::resolve() {
            Ok(paths) => {
                let config = RuviConfig::load(&paths);
                packages::run_sync(
                    &paths,
                    &config,
                    &mut std::io::stdout(),
                    &mut std::io::stderr(),
                )
            }
            Err(err) => {
                eprintln!("ruvi: {err}");
                1
            }
        };
        std::process::exit(code);
    }

    if let Some(command) = &parsed_cli.plugin_command {
        let code = match XdgPaths::resolve() {
            Ok(paths) => {
                let config = RuviConfig::load(&paths);
                packages::run_plugins(
                    command,
                    &paths,
                    &config,
                    &mut std::io::stdout(),
                    &mut std::io::stderr(),
                )
            }
            Err(err) => {
                eprintln!("ruvi: {err}");
                1
            }
        };
        std::process::exit(code);
    }

    if let Some(command) = &parsed_cli.server_command {
        let code = match XdgPaths::resolve() {
            Ok(paths) => servers::run(
                command,
                &paths,
                &mut std::io::stdout(),
                &mut std::io::stderr(),
            ),
            Err(err) => {
                eprintln!("ruvi: {err}");
                1
            }
        };
        std::process::exit(code);
    }

    if !std::io::stdout().is_terminal() {
        eprintln!("ruvi: stdout is not a terminal");
        std::process::exit(1);
    }

    let stdin_bytes = if !std::io::stdin().is_terminal() {
        let mut buf = Vec::new();
        if let Err(err) = std::io::stdin().lock().read_to_end(&mut buf) {
            eprintln!("ruvi: failed to read stdin: {err}");
            std::process::exit(1);
        }
        Some(buf)
    } else {
        None
    };

    let code = match run(parsed_cli, stdin_bytes) {
        Ok(exit_code) => exit_code,
        Err(err) => {
            eprintln!("ruvi: {err}");
            1
        }
    };

    if code != 0 {
        std::process::exit(code);
    }
}

/// Sends buffer changes to the language servers and shows a pending trust
/// question (only in Normal mode and when no other prompt is open).
/// Returns `true` when the screen needs a redraw.
fn lsp_tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let Some(lsp) = services.lsp.as_mut() else {
        return false;
    };
    let mut redraw = lsp.sync(editor, modal.mode() == Mode::Insert);
    if let Some(message) = lsp.take_message() {
        modal.set_status_message(Some(message));
        redraw = true;
    }
    if modal.mode() != Mode::Normal || modal.has_pending_confirm() {
        return redraw;
    }
    match lsp.take_prompt() {
        Some(message) => {
            editor.set_confirm_prompt(Some(message));
            true
        }
        None => redraw,
    }
}

/// What the editor does after packages of `kind` changed on disk.
fn packages_changed_event(kind: ruvi_core::packages::manager::Kind) -> AppEvent {
    use ruvi_core::packages::manager::Kind;
    match kind {
        Kind::Grammar => AppEvent::GrammarsChanged,
        Kind::Server => AppEvent::ServersChanged,
        Kind::Plugin => AppEvent::Redraw,
    }
}

/// Shows what the external plugins reported and serves their calls. Returns
/// `true` when the screen needs a redraw.
fn externals_tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let Some(externals) = services.externals.as_mut() else {
        return false;
    };
    let mut update = externals.poll(editor, modal);
    externals.watch(editor, modal);
    let mut redraw = false;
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
    if let Some(message) = update.messages.last() {
        modal.set_status_message(Some(message.clone()));
        redraw = true;
    }
    // A plugin asks before it removes anything or changes a plugin. Like the
    // language server trust question, only in Normal mode with no other
    // question on the screen.
    if modal.mode() == Mode::Normal
        && !modal.has_pending_confirm()
        && let Some(message) = externals.take_package_prompt()
    {
        editor.set_confirm_prompt(Some(message));
        redraw = true;
    }
    redraw
}

struct RuntimeServices {
    xdg_paths: Option<XdgPaths>,
    persistence: Option<PersistencePaths>,
    persistent_state: PersistentState,
    watcher: Option<FileWatcher>,
    plugins: PluginHost,
    /// Installed external plugins (`[[plugin]]`); `None` when there are none.
    externals: Option<external_plugins::Externals>,
    /// Lifecycle events waiting for [`flush_plugin_events`].
    plugin_events: Vec<PluginEvent>,
    /// Key hints last sent to the plugins, to send only changes.
    key_hints: Option<KeyHints>,
    theme: UiTheme,
    known_buffers: BTreeMap<BufferId, Option<PathBuf>>,
    ec_applied: BTreeSet<BufferId>,
    /// Keeps language servers in step with the open files (`lsp = false` turns it off).
    lsp: Option<lsp_sync::LspSync>,
    /// The file tree's popup id, when the tree is on (names its keymap context).
    tree_float: Option<FloatId>,
}

fn run(parsed_cli: ParsedCli, stdin_bytes: Option<Vec<u8>>) -> Result<i32, UiError> {
    let (xdg_paths, config, ui_theme, trusted_roots) = match XdgPaths::resolve() {
        Ok(paths) => {
            let _ = init_tracing(&paths);
            let cfg = RuviConfig::load(&paths);
            let theme =
                load_theme_or_default(&cfg.theme, &paths.themes_dir(), cfg.transparent_background);
            let trust = TrustedRoots::load_or_default(&paths);
            (Some(paths), cfg, theme, trust)
        }
        Err(_) => {
            let cfg = RuviConfig::default();
            let theme = builtin_catppuccin_mocha(cfg.transparent_background);
            (None, cfg, theme, TrustedRoots::default())
        }
    };

    // Start with zero-cost MemoryClipboard; swap in lazy OsClipboard only after Frame 1.
    let mut editor =
        EditorState::with_options(config.to_window_options(), Box::new(MemoryClipboard::new()));
    editor.set_unnamedplus(config.clipboard == "unnamedplus");
    editor.set_split_options(config.splitright, config.splitbelow);
    let mut modal = ModalEngine::with_leaders(config.leaders());
    modal.set_timeoutlen(config.timeoutlen_duration());
    modal.set_key_hints_enabled(config.which_key);
    modal.set_cmdline_completion(
        config.cmdline_completion.enabled.then(|| {
            std::sync::Arc::new(cmdline_completion::ExCompleter::new())
                as std::sync::Arc<dyn ruvi_modal::CmdlineCompleter>
        }),
        ruvi_modal::CmdlineCompletionSettings {
            enabled: config.cmdline_completion.enabled,
            max_items: config.cmdline_completion.max_items,
            visible_rows: config.cmdline_completion.visible_rows,
            min_chars: config.cmdline_completion.min_chars,
        },
    );
    modal.set_autopairs(config.autopairs);
    modal.set_ai_textobjects(config.textobjects.ai.then_some(config.textobjects.n_lines));
    modal.set_surround(config.surround.enabled.then_some(config.surround.n_lines));
    editor.set_yank_highlight(
        (config.yank_highlight > 0).then(|| Duration::from_millis(config.yank_highlight)),
    );
    editor.set_showtabline(config.showtabline);
    editor.set_window_placement(config.windows);
    editor.set_statusline_settings(StatuslineSettings {
        style: config.statusline.style.into(),
        icons: config.have_nerd_font,
        ..StatuslineSettings::default()
    });
    modal.set_search_options(config.to_search_options());
    modal.set_inccommand(config.inccommand_mode());
    modal.set_autoread(config.autoread);

    let mut startup_error: Option<String> = None;
    if let Some(bytes) = stdin_bytes {
        editor.open_bytes(&bytes, None);
    }

    let mut first_file_id = None;
    for target in &parsed_cli.files {
        match editor.open_file(&target.path) {
            Ok(id) => {
                if first_file_id.is_none() {
                    first_file_id = Some(id);
                }
            }
            Err(err) => {
                startup_error = Some(err.to_string());
            }
        }
    }
    if let Some(first_id) = first_file_id {
        editor.switch_buffer(first_id);
    }

    let (init_line, init_col) = parsed_cli.primary_cursor();
    apply_initial_cursor(&mut editor, init_line, init_col);

    if let Some(ref err_msg) = startup_error {
        modal.set_status_message(Some(err_msg.clone()));
    }

    let mut frontend = CrosstermFrontend::new()?;
    let (term_cols, term_rows) = frontend.size()?;
    let mut grid = CellGrid::new(term_cols, term_rows);

    // Render Frame 1 immediately before touching arboard, persistence, watcher, or file tree.
    render_frame_with_tree(
        &mut editor,
        &modal,
        &ui_theme,
        &mut grid,
        &mut frontend,
        None,
    )?;

    // Install lazy long-lived OS clipboard after Frame 1.
    if config.clipboard == "unnamedplus" {
        editor.set_clipboard(Box::new(OsClipboard::new()));
    }

    let (event_tx, event_rx) = mpsc::sync_channel::<AppEvent>(512);
    let (permit_tx, permit_rx) = mpsc::sync_channel::<()>(1);
    let tty_stop = Arc::new(AtomicBool::new(false));

    let mut services = init_post_frame1_services(
        &parsed_cli,
        xdg_paths,
        ui_theme,
        &config,
        &mut editor,
        &mut modal,
        event_tx.clone(),
        startup_error.is_none(),
    );
    if config.lsp
        && let Some(paths) = services.xdg_paths.clone()
    {
        services.lsp = lsp_sync::LspSync::start(paths, trusted_roots);
        if let Some(lsp) = services.lsp.as_mut() {
            lsp.sync(&mut editor, false);
        }
    }

    // `BufReadPost` for the files opened on the command line.
    flush_plugin_events(&mut editor, &mut modal, &config, &mut grid, &mut services);

    // Grammars load lazily after Frame 1; missing `ensure_installed` ones are
    // fetched and compiled on a background thread.
    let has_grammars = services.xdg_paths.is_some();
    if let Some(paths) = services.xdg_paths.clone() {
        editor.set_grammar_registry(grammar_registry(&paths, &config));
        packages::spawn_sync(
            paths,
            &config,
            event_tx.clone(),
            AppEvent::GrammarsChanged,
            AppEvent::ServersChanged,
            AppEvent::StatusMessage,
        );
    }

    if has_grammars
        || services.plugins.has_focus()
        || viewports_need_sync(&editor, grid.width(), grid.height())
    {
        render_frame_with_tree(
            &mut editor,
            &modal,
            &services.theme,
            &mut grid,
            &mut frontend,
            Some(&services.plugins),
        )?;
    }

    let tty_tx = event_tx;
    let tty_stop_flag = Arc::clone(&tty_stop);
    let _tty_handle = std::thread::Builder::new()
        .name("ruvi-tty-input".to_owned())
        .spawn(move || {
            while !tty_stop_flag.load(Ordering::Relaxed) {
                if permit_rx.recv().is_err() || tty_stop_flag.load(Ordering::Relaxed) {
                    break;
                }
                loop {
                    if tty_stop_flag.load(Ordering::Relaxed) {
                        return;
                    }
                    match poll_crossterm_event(IDLE_POLL_TIMEOUT) {
                        Ok(Some(ev)) => {
                            let app_ev = input_to_app_event(ev);
                            if tty_tx.try_send(app_ev.clone()).is_err()
                                && tty_tx.send(app_ev).is_err()
                            {
                                return;
                            }
                            break;
                        }
                        Ok(None) => continue,
                        Err(_) => return,
                    }
                }
            }
        });

    let exit_code = event_loop(
        &mut editor,
        &mut modal,
        &config,
        &mut grid,
        &mut frontend,
        &mut services,
        &event_rx,
        &permit_tx,
    )?;

    tty_stop.store(true, Ordering::SeqCst);
    drop(permit_tx);
    drop(frontend);
    Ok(exit_code)
}

#[allow(clippy::too_many_arguments)]
fn init_post_frame1_services(
    parsed_cli: &ParsedCli,
    xdg_paths: Option<XdgPaths>,
    theme: UiTheme,
    config: &RuviConfig,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    wake_tx: mpsc::SyncSender<AppEvent>,
    can_show_recovery_notice: bool,
) -> RuntimeServices {
    let persistence = xdg_paths
        .as_ref()
        .map(|p| PersistencePaths::from_data_dir(&p.data_dir));
    let persistent_state = persistence
        .as_ref()
        .and_then(|pp| PersistentState::load(&pp.state_file).ok())
        .unwrap_or_default();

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
    let project_root = if parsed_cli.pending_tree_dir.is_some() {
        tree_start.clone()
    } else {
        detect_project_root(&tree_start)
    };

    let project_git_dir = find_git_dir(&project_root);
    {
        let cwd = std::env::current_dir().ok();
        let mut statusline = editor.statusline_settings().clone();
        statusline.git_head = project_git_dir.as_deref().and_then(read_git_head);
        statusline.git_root = project_git_dir.as_ref().map(|_| match cwd.as_deref() {
            Some(cwd) if project_root.is_relative() => cwd.join(&project_root),
            _ => project_root.clone(),
        });
        statusline.cwd = cwd;
        editor.set_statusline_settings(statusline);
    }

    let mut plugins = PluginHost::new();
    let tree_float_id = editor.alloc_float_id();
    let external_wake: Arc<dyn Fn() + Send + Sync> = {
        let tx = wake_tx.clone();
        Arc::new(move || {
            let _ = tx.try_send(AppEvent::Redraw);
        })
    };
    keymaps::register_feature_defaults(
        modal.registry_mut(),
        keymaps::Features {
            file_tree: config.file_tree.then_some(tree_float_id),
            terminal: !config.external_terminal.is_empty(),
        },
    );
    let mut externals = None;
    let mut external_warnings: Vec<String> = Vec::new();
    if let Some(paths) = xdg_paths.as_ref()
        && !config.plugin.is_empty()
    {
        let wake = Arc::clone(&external_wake);
        let changed_tx = wake_tx.clone();
        let on_packages_changed: plugin_packages::OnChanged = Arc::new(move |kind| {
            let _ = changed_tx.try_send(packages_changed_event(kind));
        });
        let (loaded, warnings) = match external_plugins::sandbox_launcher() {
            Ok(sandbox) => external_plugins::Externals::load(
                config,
                paths,
                Some(&project_root),
                sandbox.as_ref(),
                wake,
                on_packages_changed,
            ),
            // Never fall back to running plugins without their sandbox.
            Err(err) => (None, vec![format!("Plugins are off: {err}")]),
        };
        externals = loaded;
        external_warnings = warnings;
    }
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
        tracing::warn!("{warning}");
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
        tracing::warn!("{}", external_warnings.join("; "));
        modal.set_status_message(Some(first.clone()));
    }
    if externals.is_some() {
        plugins.register(plugin_views::plugin_spec(plugin_views::ViewSizes::from(
            &config.plugins,
        )));
    }
    if config.file_tree {
        plugins.register(file_tree::plugin_spec(
            project_root.clone(),
            tree_float_id,
            config.have_nerd_font,
        ));
    }
    if !config.external_terminal.is_empty() {
        plugins.register(plugins::external_term::plugin_spec(
            config.external_terminal.clone(),
        ));
    }
    plugins.register(plugins::picker::plugin_spec(
        project_root.clone(),
        config.have_nerd_font,
    ));
    if let Some(paths) = xdg_paths.as_ref() {
        let message_tx = wake_tx.clone();
        let root = std::env::current_dir()
            .map_or_else(|_| project_root.clone(), |cwd| cwd.join(&project_root));
        plugins.register(plugins::agents::plugin_spec(
            root,
            paths.data_dir.clone(),
            Arc::new(move |message| {
                let _ = message_tx.try_send(AppEvent::StatusMessage(message));
            }),
        ));
    }
    if let Some(paths) = xdg_paths.clone() {
        let (wake_tx, change_tx) = (wake_tx.clone(), wake_tx.clone());
        plugins.register(plugins::packages::plugin_spec(
            paths,
            packages::wanted(config),
            plugins::packages::Hooks {
                wake: Arc::new(move || {
                    let _ = wake_tx.try_send(AppEvent::Redraw);
                }),
                on_changed: Arc::new(move |kind| {
                    let _ = change_tx.try_send(packages_changed_event(kind));
                }),
            },
        ));
    }
    if config.which_key {
        plugins.register(which_key::plugin_spec(config.have_nerd_font));
    }
    if let Some(ref dir) = parsed_cli.pending_tree_dir
        && config.file_tree
    {
        plugins.load(file_tree::PLUGIN_NAME);
        if let Some(tree) = plugins.get_mut::<FileTree>() {
            tree.open(Some(dir.clone()));
        }
    }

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
        }
    }

    if let Some(ext) = externals.as_mut() {
        ext.start_startup_plugins();
    }

    let mut services = RuntimeServices {
        tree_float: config.file_tree.then_some(tree_float_id),
        xdg_paths,
        persistence,
        persistent_state,
        watcher,
        plugins,
        externals,
        plugin_events: Vec::new(),
        key_hints: None,
        theme,
        known_buffers: BTreeMap::new(),
        ec_applied: BTreeSet::new(),
        lsp: None,
    };

    sync_buffer_services(
        editor,
        modal,
        &mut services,
        config,
        can_show_recovery_notice,
    );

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

#[allow(clippy::too_many_arguments)]
fn event_loop(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut CrosstermFrontend,
    services: &mut RuntimeServices,
    event_rx: &mpsc::Receiver<AppEvent>,
    permit_tx: &mpsc::SyncSender<()>,
) -> Result<i32, UiError> {
    let mut raw_burst: Vec<AppEvent> = Vec::with_capacity(32);
    let mut coalesced: Vec<AppEvent> = Vec::with_capacity(32);
    let mut tty_permit_held = permit_tx.try_send(()).is_ok();
    let mut last_key_at = Instant::now();
    let mut cursor_hold_fired = false;
    let mut last_mode = modal.mode();
    let updatetime = Duration::from_millis(config.updatetime);

    loop {
        raw_burst.clear();
        coalesced.clear();

        let now = Instant::now();
        let hold_armed = !cursor_hold_fired
            && matches!(modal.mode(), Mode::Normal)
            && services.plugins.wants(EventKind::CursorHold);
        let hold_wait =
            hold_armed.then(|| updatetime.saturating_sub(now.duration_since(last_key_at)));
        let pending_wait = modal.pending_timeout();
        let watcher_wait = services
            .watcher
            .as_ref()
            .and_then(|w| w.next_debounce_deadline())
            .map(|dl| dl.saturating_duration_since(now));
        let syntax_wait = editor.syntax_pending().then_some(SYNTAX_RETRY_DELAY);
        let yank_wait = editor
            .yank_flash_deadline()
            .map(|dl| dl.saturating_duration_since(now));
        let wait_timeout = [
            pending_wait,
            watcher_wait,
            syntax_wait,
            hold_wait,
            yank_wait,
        ]
        .into_iter()
        .flatten()
        .min();

        let first_event = match wait_timeout {
            Some(dur) => match event_rx.recv_timeout(dur) {
                Ok(ev) => Some(ev),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
            },
            None => match event_rx.recv() {
                Ok(ev) => Some(ev),
                Err(_) => return Ok(0),
            },
        };

        let mut needs_redraw = false;

        if let Some(ev) = first_event {
            if matches!(ev, AppEvent::Input(_) | AppEvent::Resize { .. }) {
                tty_permit_held = false;
            }
            raw_burst.push(ev);
            while raw_burst.len() < MAX_BURST_EVENTS {
                match event_rx.try_recv() {
                    Ok(next) => {
                        if matches!(next, AppEvent::Input(_) | AppEvent::Resize { .. }) {
                            tty_permit_held = false;
                        }
                        raw_burst.push(next);
                    }
                    Err(_) => break,
                }
            }
        } else {
            if modal.pending_timeout().is_some_and(|d| d.is_zero()) {
                let actions = modal.on_timeout();
                if let Some(exit_code) =
                    execute_actions(actions, editor, modal, config, grid, frontend, services)?
                {
                    return Ok(exit_code);
                }
                needs_redraw = true;
            }
            if process_watcher_events(editor, modal, config, frontend, services) {
                needs_redraw = true;
            }
            if editor.syntax_pending() {
                needs_redraw = true;
            }
            if editor.expire_yank_flash(Instant::now()) {
                needs_redraw = true;
            }
            if hold_armed && last_key_at.elapsed() >= updatetime {
                cursor_hold_fired = true;
                services.plugin_events.push(PluginEvent::CursorHold);
            }
            note_key_hints(last_mode, modal, services);
            note_mode_change(&mut last_mode, modal, services);
            if flush_plugin_events(editor, modal, config, grid, services) {
                needs_redraw = true;
            }
            if lsp_tick(editor, modal, services) {
                needs_redraw = true;
            }
            if externals_tick(editor, modal, services) {
                needs_redraw = true;
            }
            if needs_redraw {
                render_frame_with_tree(
                    editor,
                    modal,
                    &services.theme,
                    grid,
                    frontend,
                    Some(&services.plugins),
                )?;
            }
            if !tty_permit_held && permit_tx.try_send(()).is_ok() {
                tty_permit_held = true;
            }
            continue;
        }

        coalesce_events(&raw_burst, &mut coalesced);

        for event in coalesced.drain(..) {
            match event {
                AppEvent::Resize { cols, rows } => {
                    grid.resize(cols, rows);
                    sync_viewport(editor, cols, rows);
                    frontend.invalidate_all();
                    needs_redraw = true;
                }
                AppEvent::Redraw | AppEvent::Tick => {
                    needs_redraw = true;
                }
                AppEvent::WatcherWake => {
                    if process_watcher_events(editor, modal, config, frontend, services) {
                        needs_redraw = true;
                    }
                }
                AppEvent::GrammarsChanged => {
                    if let Some(paths) = services.xdg_paths.as_ref() {
                        editor.set_grammar_registry(grammar_registry(paths, config));
                    }
                    needs_redraw = true;
                }
                AppEvent::ServersChanged => {
                    if let Some(lsp) = services.lsp.as_ref() {
                        lsp.servers_changed();
                    }
                }
                AppEvent::StatusMessage(message) => {
                    modal.set_status_message(Some(message));
                    needs_redraw = true;
                }
                AppEvent::Input(input) => match input {
                    InputEvent::Key(key_ev) => {
                        if let Some(kp) = map_ui_key_event(key_ev) {
                            last_key_at = Instant::now();
                            cursor_hold_fired = false;
                            let term = (grid.width(), grid.height());
                            if let Some(redraw) = services
                                .lsp
                                .as_mut()
                                .and_then(|lsp| lsp.menu_key(editor, kp))
                            {
                                needs_redraw |= redraw;
                            } else if let Some(message) =
                                services.lsp.as_mut().and_then(|lsp| lsp.trust_key(kp))
                            {
                                // An empty message means the prompt is still open.
                                if !message.is_empty() {
                                    editor.set_confirm_prompt(None);
                                    modal.set_status_message(Some(message));
                                }
                                needs_redraw = true;
                            } else if let Some(message) = services
                                .externals
                                .as_mut()
                                .and_then(|ext| ext.package_key(kp))
                            {
                                if !message.is_empty() {
                                    editor.set_confirm_prompt(None);
                                    modal.set_status_message(Some(message));
                                }
                                needs_redraw = true;
                            } else if services
                                .plugins
                                .get_mut::<WhichKey>()
                                .is_some_and(|wk| wk.scroll_key(kp, term))
                            {
                                needs_redraw = true;
                            } else if let Some(requests) =
                                services
                                    .plugins
                                    .handle_key(kp, editor, modal.registry(), term)
                            {
                                apply_host_requests(
                                    requests, editor, modal, config, grid, services,
                                );
                                needs_redraw = true;
                            } else {
                                let ctx = build_scope_context(editor);
                                let actions = modal.handle_key(kp, &ctx);
                                if let Some(exit_code) = execute_actions(
                                    actions, editor, modal, config, grid, frontend, services,
                                )? {
                                    return Ok(exit_code);
                                }
                                needs_redraw = true;
                            }
                        }
                    }
                    InputEvent::Paste(text) => {
                        if !services.plugins.has_focus() {
                            let actions = modal.handle_paste(text);
                            if let Some(exit_code) = execute_actions(
                                actions, editor, modal, config, grid, frontend, services,
                            )? {
                                return Ok(exit_code);
                            }
                            needs_redraw = true;
                        }
                    }
                    InputEvent::Mouse(mouse) => {
                        if !config.mouse {
                            // `mouse` disabled: ignore all mouse input.
                        } else if services.plugins.has_focus() {
                            let term = (grid.width(), grid.height());
                            if let Some((changed, requests)) =
                                services
                                    .plugins
                                    .handle_mouse(mouse, editor, modal.registry(), term)
                            {
                                apply_host_requests(
                                    requests, editor, modal, config, grid, services,
                                );
                                needs_redraw |= changed;
                            }
                        } else if handle_mouse_event(mouse, editor, modal, grid) {
                            needs_redraw = true;
                        }
                    }
                    InputEvent::Resize { cols, rows } => {
                        grid.resize(cols, rows);
                        sync_viewport(editor, cols, rows);
                        frontend.invalidate_all();
                        needs_redraw = true;
                    }
                    InputEvent::FocusGained | InputEvent::FocusLost => {}
                },
            }
        }

        if process_watcher_events(editor, modal, config, frontend, services) {
            needs_redraw = true;
        }
        note_key_hints(last_mode, modal, services);
        note_mode_change(&mut last_mode, modal, services);
        if flush_plugin_events(editor, modal, config, grid, services) {
            needs_redraw = true;
        }
        if lsp_tick(editor, modal, services) {
            needs_redraw = true;
        }
        if externals_tick(editor, modal, services) {
            needs_redraw = true;
        }

        if needs_redraw {
            render_frame_with_tree(
                editor,
                modal,
                &services.theme,
                grid,
                frontend,
                Some(&services.plugins),
            )?;
        }

        if !tty_permit_held && permit_tx.try_send(()).is_ok() {
            tty_permit_held = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn execute_actions(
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

        match modal.execute_action(action, editor) {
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
                                Some(&services.plugins),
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
                                Some(&services.plugins),
                            )?;
                        }
                    }
                    DispatchOutcome::OpenHelp(topic) => {
                        open_help_topic(topic.as_deref(), editor, modal, services.tree_float);
                        if viewports_need_sync(editor, grid.width(), grid.height()) {
                            sync_viewport(editor, grid.width(), grid.height());
                        }
                    }
                    DispatchOutcome::Custom(cmd_id)
                        if lsp_refactor::is_refactor_command(cmd_id.as_str()) =>
                    {
                        let message = lsp_refactor::run_command(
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
                        if lsp_nav::kind_of_command(cmd_id.as_str()).is_some() =>
                    {
                        if let Some(kind) = lsp_nav::kind_of_command(cmd_id.as_str()) {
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

fn open_help_topic(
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
fn open_help_buffer(text: &str, title: &str, editor: &mut EditorState, modal: &mut ModalEngine) {
    // Help in tabs is reused from any tab; help in splits only from this one (Vim).
    let help_in_tabs = editor.window_placement().mode_for(WindowKind::Help) == WindowOpen::Tab;
    let candidates: Vec<WindowId> = if help_in_tabs {
        editor.tabs().values().flatten().copied().collect()
    } else {
        editor
            .tabs()
            .get(&editor.active_tab_id())
            .cloned()
            .unwrap_or_default()
    };
    let existing_help_win = candidates.into_iter().find(|wid| {
        editor
            .window(*wid)
            .and_then(|w| editor.buffer(w.buffer_id))
            .is_some_and(|b| b.filetype() == Some("help"))
    });

    if let Some(wid) = existing_help_win {
        editor.focus_window(wid);
    } else {
        editor.open_window(WindowKind::Help, SplitAxis::Horizontal, false);
    }
    let buf_id = editor.open_text(text, None);
    if let Some(buf) = editor.buffer_mut(buf_id) {
        buf.set_readonly(true);
        buf.set_filetype(Some(CompactString::const_new("help")));
        buf.mark_saved();
    }
    modal.set_status_message(Some(format!("Help: {title}")));
}

fn apply_host_requests(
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
            HostRequest::RevealInTree(path) => {
                if config.file_tree {
                    services.plugins.load(file_tree::PLUGIN_NAME);
                    if let Some(tree) = services.plugins.get_mut::<FileTree>() {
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
                services
                    .plugin_events
                    .push(PluginEvent::FileDidRename { old_path, new_path });
            }
            HostRequest::PathRemoved(path) => {
                if let Some(ref mut w) = services.watcher {
                    let _ = w.unwatch_buffer_file(&path);
                }
            }
        }
    }
}

/// Queues a [`PluginEvent::KeyHints`] when what can follow the typed keys
/// changed. Entering charwise Visual shows its motions until the next key,
/// like which-key.
fn note_key_hints(last_mode: Mode, modal: &ModalEngine, services: &mut RuntimeServices) {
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
fn note_mode_change(last_mode: &mut Mode, modal: &ModalEngine, services: &mut RuntimeServices) {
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
fn flush_plugin_events(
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

fn sync_buffer_services(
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

            if !services.ec_applied.contains(&bid) {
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
                services.ec_applied.insert(bid);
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

fn on_buffer_saved(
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
    if let Some(lsp) = services.lsp.as_mut() {
        lsp.saved(editor, bid);
    }

    let norm = normalize_watch_path(path);
    services.persistent_state.record_mru(norm.clone());
    if bid == editor.active_buffer_id() {
        let (row, byte_col) = editor.cursor_row_byte_col();
        services
            .persistent_state
            .set_last_cursor(norm, row.0, byte_col);
    }
}

fn persist_state_on_exit(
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
                .set_last_cursor(norm, row.0, byte_col);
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

fn process_watcher_events(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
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
        match ev {
            WatchEvent::ThemeChanged(_) => {
                if let Some(ref xp) = services.xdg_paths {
                    services.theme = load_theme_or_default(
                        &config.theme,
                        &xp.themes_dir(),
                        config.transparent_background,
                    );
                    services.plugin_events.push(PluginEvent::ColorScheme);
                    frontend.invalidate_all();
                    changed = true;
                }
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
                    let suppressed = watcher.is_suppressed(&changed_path, now);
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

fn build_scope_context(editor: &EditorState) -> ScopeContext {
    let mut ctx = ScopeContext::new(editor.active_buffer_id());
    if let Some(ft) = editor.active_buffer().filetype() {
        ctx = ctx.with_filetype(ft);
    }
    ctx
}

fn viewports_need_sync(editor: &EditorState, term_cols: u16, term_rows: u16) -> bool {
    let (rects, _, content_area) = editor.compute_tab_layout(term_cols, term_rows);
    if editor.last_layout_area() != content_area {
        return true;
    }
    for wr in rects {
        let Some(win) = editor.window(wr.window_id) else {
            return true;
        };
        let Some(buf) = editor.buffer(win.buffer_id) else {
            return true;
        };
        let gutter = gutter_width(buf.len_lines(), &win.options);
        let text_cols = wr.rect.width.saturating_sub(gutter).max(1);
        let text_rows = if wr.rect.height >= 2 {
            wr.rect.height - 1
        } else {
            1
        };
        if win.viewport() != (text_cols, text_rows) {
            return true;
        }
    }
    false
}

/// Longest time one frame spends parsing; big files finish over several frames.
const SYNTAX_FRAME_BUDGET: Duration = Duration::from_millis(8);
/// Delay before resuming an unfinished parse when no input arrives.
const SYNTAX_RETRY_DELAY: Duration = Duration::from_millis(1);

fn grammar_registry(paths: &XdgPaths, config: &RuviConfig) -> Arc<GrammarRegistry> {
    Arc::new(
        GrammarRegistry::new(Some(paths.grammars_dir()))
            .with_disabled(config.treesitter.disabled.iter().cloned()),
    )
}

fn sync_viewport(editor: &mut EditorState, term_cols: u16, term_rows: u16) {
    editor.sync_visible_viewports(term_cols, term_rows, gutter_width);
}

#[cfg(test)]
fn render_frame<F: Frontend>(
    editor: &mut EditorState,
    modal: &ModalEngine,
    theme: &UiTheme,
    grid: &mut CellGrid,
    frontend: &mut F,
) -> Result<(), UiError> {
    render_frame_with_tree(editor, modal, theme, grid, frontend, None)
}

fn render_frame_with_tree<F: Frontend>(
    editor: &mut EditorState,
    modal: &ModalEngine,
    theme: &UiTheme,
    grid: &mut CellGrid,
    frontend: &mut F,
    plugins: Option<&PluginHost>,
) -> Result<(), UiError> {
    let (term_cols, term_rows) = frontend.size().unwrap_or((grid.width(), grid.height()));
    if term_cols != grid.width() || term_rows != grid.height() {
        grid.resize(term_cols, term_rows);
    }
    if viewports_need_sync(editor, term_cols, term_rows) {
        sync_viewport(editor, term_cols, term_rows);
    }
    editor.sync_syntax(SYNTAX_FRAME_BUDGET);
    editor.prune_cursor_float(matches!(modal.mode().label(), "NORMAL"));
    editor.set_visual_selection(modal.visual_selection_snapshot(editor));
    let snapshot = editor.render_snapshot(
        modal.mode().label(),
        modal.cmdline_snapshot(),
        modal.status_message(),
    );
    render_snapshot_to_grid(&snapshot, grid, theme);
    if let Some(plugins) = plugins {
        plugins.render(grid, theme);
    }
    frontend.render(grid)
}

fn handle_mouse_event(
    mouse: MouseEvent,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    grid: &CellGrid,
) -> bool {
    match mouse.kind {
        MouseKind::ScrollDown | MouseKind::ScrollUp => {
            let delta = if matches!(mouse.kind, MouseKind::ScrollDown) {
                MOUSE_SCROLL_LINES as isize
            } else {
                -(MOUSE_SCROLL_LINES as isize)
            };
            let (rects, _, _) = editor.compute_tab_layout(grid.width(), grid.height());
            let target_win = rects
                .iter()
                .find(|wr| rect_contains(wr.rect, mouse.column, mouse.row))
                .map_or_else(|| editor.active_window_id(), |wr| wr.window_id);
            editor.scroll_window_vertical(target_win, delta).is_some()
        }
        MouseKind::Down(MouseButton::Left) => {
            let term_cols = grid.width();
            let term_rows = grid.height();

            // Row 0 displays the tabline (`showtabline`, default with >= 2 tabpages).
            if editor.tabline_shown(term_rows) && mouse.row == 0 {
                let tabs = editor.tab_snapshots();
                if tabline_close_hit(&tabs, term_cols, mouse.column, mouse.row) {
                    // Neovim's `X` closes the current tabpage.
                    modal.exit_visual_on_focus_change();
                    if editor.close_tab().is_err() {
                        return false;
                    }
                    if viewports_need_sync(editor, term_cols, term_rows) {
                        sync_viewport(editor, term_cols, term_rows);
                    }
                    return true;
                }
                if let Some(target_tab) =
                    tabline_hit_test(&tabs, term_cols, mouse.column, mouse.row)
                {
                    if target_tab != editor.active_tab_id() {
                        modal.exit_visual_on_focus_change();
                        editor.switch_tab(target_tab);
                        if viewports_need_sync(editor, term_cols, term_rows) {
                            sync_viewport(editor, term_cols, term_rows);
                        }
                        return true;
                    }
                    return false;
                }
                return false;
            }

            let (rects, _, _) = editor.compute_tab_layout(term_cols, term_rows);
            let Some(wr) = rects
                .iter()
                .find(|wr| rect_contains(wr.rect, mouse.column, mouse.row))
                .copied()
            else {
                return false;
            };

            let focus_changed = wr.window_id != editor.active_window_id();
            if focus_changed {
                modal.exit_visual_on_focus_change();
                editor.focus_window(wr.window_id);
                if viewports_need_sync(editor, term_cols, term_rows) {
                    sync_viewport(editor, term_cols, term_rows);
                }
            }

            if let Some(row) = fold_marker_hit(editor, wr.rect, mouse.column, mouse.row)
                && editor.toggle_fold_starting_at(row)
            {
                return true;
            }

            modal.mouse_press(editor);

            let in_diff_mode = editor.window(wr.window_id).is_some_and(|w| w.diff_mode);
            let diff_fillers = if in_diff_mode {
                if viewports_need_sync(editor, term_cols, term_rows) {
                    sync_viewport(editor, term_cols, term_rows);
                }
                editor.window_diff_filler_before(wr.window_id)
            } else {
                None
            };

            let target_char = editor.window(wr.window_id).and_then(|win| {
                let buf = editor.buffer(win.buffer_id)?;
                window_click_to_char_idx(
                    mouse.column,
                    mouse.row,
                    wr.rect,
                    win,
                    buf,
                    modal.mode(),
                    diff_fillers.as_ref(),
                )
            });

            if let Some(ch) = target_char {
                editor.set_cursor(ch);
                true
            } else {
                focus_changed
            }
        }
        MouseKind::Drag(MouseButton::Left) => {
            // Neovim `<LeftDrag>`: selection stays inside the window where the press landed
            // (the active one), so drags over other windows or the tabline are ignored.
            let term_cols = grid.width();
            let term_rows = grid.height();
            if editor.tabline_shown(term_rows) && mouse.row == 0 {
                return false;
            }
            let active = editor.active_window_id();
            let (rects, _, _) = editor.compute_tab_layout(term_cols, term_rows);
            let Some(wr) = rects.iter().find(|wr| wr.window_id == active).copied() else {
                return false;
            };
            let diff_fillers = if editor.window(active).is_some_and(|w| w.diff_mode) {
                editor.window_diff_filler_before(active)
            } else {
                None
            };
            // Neovim lets a drag past the end of a line select its line break, so clamp
            // like Insert mode (cursor may sit one past the last char).
            let target_char = editor.window(active).and_then(|win| {
                let buf = editor.buffer(win.buffer_id)?;
                window_click_to_char_idx(
                    mouse.column,
                    mouse.row,
                    wr.rect,
                    win,
                    buf,
                    Mode::Insert,
                    diff_fillers.as_ref(),
                )
            });
            let Some(ch) = target_char else {
                return false;
            };
            modal.mouse_drag(editor, ch).is_ok()
        }
        _ => false,
    }
}

/// Converts a [`ruvi_tui::ui::InputEvent`] into an [`AppEvent`].
#[must_use]
pub fn input_to_app_event(ev: InputEvent) -> AppEvent {
    match ev {
        InputEvent::Resize { cols, rows } => AppEvent::Resize { cols, rows },
        other => AppEvent::Input(other),
    }
}

/// Coalesces a burst of [`AppEvent`]s, folding consecutive `Resize` events into the
/// latest dimensions and preserving `Input` ordering.
pub fn coalesce_events(raw: &[AppEvent], out: &mut Vec<AppEvent>) {
    out.clear();
    for ev in raw {
        match ev {
            AppEvent::Resize { cols, rows } => {
                if let Some(AppEvent::Resize {
                    cols: prev_c,
                    rows: prev_r,
                }) = out.last_mut()
                {
                    *prev_c = *cols;
                    *prev_r = *rows;
                } else {
                    out.push(AppEvent::Resize {
                        cols: *cols,
                        rows: *rows,
                    });
                }
            }
            AppEvent::Redraw => {
                if !matches!(out.last(), Some(AppEvent::Redraw)) {
                    out.push(AppEvent::Redraw);
                }
            }
            AppEvent::WatcherWake => {
                if !matches!(out.last(), Some(AppEvent::WatcherWake)) {
                    out.push(AppEvent::WatcherWake);
                }
            }
            AppEvent::Tick => {
                if !matches!(out.last(), Some(AppEvent::Tick)) {
                    out.push(AppEvent::Tick);
                }
            }
            AppEvent::GrammarsChanged => {
                if !out.contains(&AppEvent::GrammarsChanged) {
                    out.push(AppEvent::GrammarsChanged);
                }
            }
            AppEvent::ServersChanged => {
                if !out.contains(&AppEvent::ServersChanged) {
                    out.push(AppEvent::ServersChanged);
                }
            }
            AppEvent::Input(_) | AppEvent::StatusMessage(_) => out.push(ev.clone()),
        }
    }
}

/// Translates a terminal [`ruvi_tui::ui::KeyEvent`] into a modal [`KeyPress`].
///
/// Key-release transitions, `SUPER`/`HYPER`-modified keys, and non-editing hardware
/// lock/media keys return `None`.
#[must_use]
pub fn map_ui_key_event(ev: UiKeyEvent) -> Option<KeyPress> {
    if ev.kind == KeyEventKind::Release {
        return None;
    }

    if ev.modifiers.contains(UiKeyModifiers::SUPER) || ev.modifiers.contains(UiKeyModifiers::HYPER)
    {
        return None;
    }

    let mut shift = ev.modifiers.contains(UiKeyModifiers::SHIFT);
    let ctrl = ev.modifiers.contains(UiKeyModifiers::CONTROL);
    let alt =
        ev.modifiers.contains(UiKeyModifiers::ALT) || ev.modifiers.contains(UiKeyModifiers::META);

    let code = match ev.code {
        UiKeyCode::Char(c) => {
            if ctrl && !shift && c.is_ascii_uppercase() {
                // Kitty `REPORT_ALTERNATE_KEYS` emits `CSI 97:65;6u` as `Char('A') + CONTROL`
                // with `SHIFT` cleared by `crossterm`; promote back to `<C-S-a>`.
                shift = true;
                ModalKeyCode::Char(c.to_ascii_lowercase())
            } else {
                ModalKeyCode::Char(c)
            }
        }
        UiKeyCode::Enter => ModalKeyCode::Enter,
        UiKeyCode::Esc => ModalKeyCode::Esc,
        UiKeyCode::Backspace => ModalKeyCode::Backspace,
        UiKeyCode::Tab => ModalKeyCode::Tab,
        UiKeyCode::BackTab => ModalKeyCode::BackTab,
        UiKeyCode::Left => ModalKeyCode::Left,
        UiKeyCode::Down => ModalKeyCode::Down,
        UiKeyCode::Up => ModalKeyCode::Up,
        UiKeyCode::Right => ModalKeyCode::Right,
        UiKeyCode::Home => ModalKeyCode::Home,
        UiKeyCode::End => ModalKeyCode::End,
        UiKeyCode::PageUp => ModalKeyCode::PageUp,
        UiKeyCode::PageDown => ModalKeyCode::PageDown,
        UiKeyCode::Delete => ModalKeyCode::Delete,
        UiKeyCode::Insert => ModalKeyCode::Insert,
        UiKeyCode::F(n) if (1..=24).contains(&n) => ModalKeyCode::F(n),
        UiKeyCode::Null => {
            return Some(KeyPress::new(
                ModalKeyCode::Char(' '),
                ModalKeyModifiers::CTRL,
            ));
        }
        UiKeyCode::F(_)
        | UiKeyCode::CapsLock
        | UiKeyCode::ScrollLock
        | UiKeyCode::NumLock
        | UiKeyCode::PrintScreen
        | UiKeyCode::Pause
        | UiKeyCode::Menu
        | UiKeyCode::KeypadBegin => return None,
    };

    let modifiers = ModalKeyModifiers::new(shift, ctrl, alt);
    Some(KeyPress::new(code, modifiers).normalized())
}

/// Applies optional 1-based `(line, col)` CLI jump coordinates to `editor`'s active buffer.
pub fn apply_initial_cursor(
    editor: &mut EditorState,
    line_1based: Option<usize>,
    col_1based: Option<usize>,
) {
    let Some(line_1) = line_1based else {
        return;
    };
    let buf = editor.active_buffer();
    let last_row = buf.len_lines().max(1) - 1;
    let target_row = line_1.saturating_sub(1).min(last_row);
    let rope = buf.rope();
    let line_slice = rope.line(target_row);
    let mut content_len = line_slice.len_chars();
    if content_len > 0 && line_slice.char(content_len - 1) == '\n' {
        content_len -= 1;
    }
    if content_len > 0 && line_slice.char(content_len - 1) == '\r' {
        content_len -= 1;
    }
    let col_0 = col_1based
        .unwrap_or(1)
        .saturating_sub(1)
        .min(content_len.saturating_sub(1));
    let char_idx = rope.line_to_char(target_row) + col_0;
    editor.set_cursor(CharIdx(char_idx));
}

const fn rect_contains(rect: Rect, col: u16, row: u16) -> bool {
    col >= rect.col
        && col < rect.col.saturating_add(rect.width)
        && row >= rect.row
        && row < rect.row.saturating_add(rect.height)
}

/// The buffer row whose fold marker (after the line numbers, `foldcolumn`)
/// the active window shows at screen `(col, row)`.
fn fold_marker_hit(editor: &EditorState, rect: Rect, col: u16, row: u16) -> Option<usize> {
    let win = editor.active_window();
    let line_count = editor.buffer(win.buffer_id)?.len_lines();
    let offset = fold_marker_offset(line_count, &win.options)?;
    let gutter = gutter_width(line_count, &win.options).min(rect.width.saturating_sub(1));
    if win.diff_mode || offset >= gutter || col != rect.col + offset || row < rect.row {
        return None;
    }
    let rel_row = usize::from(row - rect.row);
    let text_rows = if rect.height >= 2 {
        rect.height - 1
    } else {
        rect.height
    };
    if rel_row >= usize::from(text_rows) {
        return None;
    }
    let entry = win
        .display_map()
        .visual_row(VisualRow(win.top_visual_row.0 + rel_row))?;
    (!entry.is_continuation).then_some(entry.buffer_row.0)
}

fn window_click_to_char_idx(
    mouse_col: u16,
    mouse_row: u16,
    win_rect: Rect,
    win: &WindowState,
    buf: &Buffer,
    mode: Mode,
    diff_filler_before: Option<&BTreeMap<BufferRow, u16>>,
) -> Option<CharIdx> {
    if !rect_contains(win_rect, mouse_col, mouse_row) {
        return None;
    }

    let rel_row = mouse_row - win_rect.row;
    let rel_col = mouse_col - win_rect.col;
    let text_rows = if win_rect.height >= 2 {
        win_rect.height - 1
    } else {
        win_rect.height
    };
    if rel_row >= text_rows {
        return None;
    }

    let line_count = buf.len_lines().max(1);
    let gutter = gutter_width(line_count, &win.options).min(win_rect.width.saturating_sub(1));
    let dm = win.display_map();

    let vrow_idx = if let Some(fillers) = diff_filler_before.filter(|m| !m.is_empty()) {
        let mut cur_vrow = win.top_visual_row.0;
        let mut screen_offset: u16 = 0;
        let mut filler_checked_row: Option<BufferRow> = None;
        let mut pending_fillers: u16 = 0;
        let mut resolved: Option<usize> = None;

        while screen_offset < text_rows {
            let Some(entry) = dm.visual_row(VisualRow(cur_vrow)) else {
                break;
            };
            if !entry.is_continuation && filler_checked_row != Some(entry.buffer_row) {
                filler_checked_row = Some(entry.buffer_row);
                pending_fillers = fillers.get(&entry.buffer_row).copied().unwrap_or(0);
            }
            if pending_fillers > 0 {
                pending_fillers -= 1;
                if screen_offset == rel_row {
                    return None;
                }
                screen_offset += 1;
                continue;
            }
            if screen_offset == rel_row {
                resolved = Some(cur_vrow);
                break;
            }
            cur_vrow += 1;
            screen_offset += 1;
        }
        resolved?
    } else {
        let idx = win.top_visual_row.0 + usize::from(rel_row);
        dm.visual_row(VisualRow(idx))?;
        idx
    };

    let left_col = if win.options.wrap { 0 } else { win.left_col.0 };
    let vcol = left_col + usize::from(rel_col.saturating_sub(gutter));
    let rope = buf.rope();
    let bp = dm.visual_to_buffer(VisualRow(vrow_idx), DisplayCol(vcol), rope);

    if bp.row.0 >= buf.len_lines() {
        return None;
    }

    let line_slice = rope.line(bp.row.0);
    let mut content_chars = line_slice.len_chars();
    if content_chars > 0 && line_slice.char(content_chars - 1) == '\n' {
        content_chars -= 1;
    }
    if content_chars > 0 && line_slice.char(content_chars - 1) == '\r' {
        content_chars -= 1;
    }

    let line_start_byte = rope.line_to_byte(bp.row.0);
    let line_start_char = rope.line_to_char(bp.row.0);
    let raw_char = rope.byte_to_char((line_start_byte + bp.byte_col).min(buf.len_bytes()));
    let rel_char = raw_char.saturating_sub(line_start_char);
    let max_rel_char = if matches!(mode, Mode::Insert | Mode::Select) {
        content_chars
    } else {
        content_chars.saturating_sub(1)
    };
    Some(CharIdx(line_start_char + rel_char.min(max_rel_char)))
}

/// Maps a 0-based terminal mouse `(col, row)` click to a buffer [`CharIdx`]
/// through [`ruvi_core::display_map::DisplayMap::visual_to_buffer`], respecting split-pane
/// rectangles, tabline row `0`, diff filler lines, gutter width, horizontal `left_col`,
/// `breakindent`, tabs, wide graphemes, and Normal/Insert/Visual end-of-line clamping.
#[must_use]
pub fn mouse_click_to_char_idx(
    mouse_col: u16,
    mouse_row: u16,
    term_cols: u16,
    term_rows: u16,
    editor: &EditorState,
    mode: Mode,
) -> Option<CharIdx> {
    if editor.tabline_shown(term_rows) && mouse_row == 0 {
        return None;
    }
    let (rects, _, _) = editor.compute_tab_layout(term_cols, term_rows);
    let wr = rects
        .iter()
        .find(|wr| rect_contains(wr.rect, mouse_col, mouse_row))?;
    let win = editor.window(wr.window_id)?;
    let buf = editor.buffer(win.buffer_id)?;
    let diff_fillers = if win.diff_mode {
        editor.window_diff_filler_before(wr.window_id)
    } else {
        None
    };
    window_click_to_char_idx(
        mouse_col,
        mouse_row,
        wr.rect,
        win,
        buf,
        mode,
        diff_fillers.as_ref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records the lifecycle events it receives.
    struct EventLog(std::rc::Rc<std::cell::RefCell<Vec<crate::plugin::EventKind>>>);

    impl crate::plugin::Plugin for EventLog {
        fn name(&self) -> &'static str {
            "event_log"
        }
        fn on_event(&mut self, event: &PluginEvent, _cx: &mut crate::plugin::PluginContext<'_>) {
            self.0.borrow_mut().push(event.kind());
        }
    }

    #[test]
    fn insert_and_yank_events_reach_subscribed_plugins() {
        use crate::plugin::{LoadOn, PluginSpec};

        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut plugins = PluginHost::new();
        let sink = std::rc::Rc::clone(&log);
        plugins.register(PluginSpec {
            name: "event_log",
            load_on: LoadOn::Lazy,
            events: &[
                EventKind::InsertEnter,
                EventKind::InsertLeave,
                EventKind::TextYankPost,
            ],
            command_prefix: None,
            factory: Box::new(move || Box::new(EventLog(sink))),
        });
        let mut services = RuntimeServices {
            xdg_paths: None,
            persistence: None,
            persistent_state: PersistentState::default(),
            watcher: None,
            plugins,
            externals: None,
            plugin_events: Vec::new(),
            key_hints: None,
            theme: UiTheme::default(),
            known_buffers: BTreeMap::new(),
            ec_applied: BTreeSet::new(),
            lsp: None,
            tree_float: None,
        };
        let mut editor = EditorState::new();
        editor.open_text("hello\n", None);
        let mut modal = ModalEngine::new();
        let mut grid = CellGrid::new(40, 10);
        let config = RuviConfig::default();
        let mut last_mode = modal.mode();

        let press = |keys: &str, editor: &mut EditorState, modal: &mut ModalEngine| {
            for kp in ruvi_modal::KeySequence::parse(keys).unwrap().as_slice() {
                let ctx = build_scope_context(editor);
                for act in modal.handle_key(*kp, &ctx) {
                    let _ = modal.execute_action(act, editor);
                }
            }
        };
        for keys in ["yy", "i", "<Esc>"] {
            press(keys, &mut editor, &mut modal);
            note_mode_change(&mut last_mode, &modal, &mut services);
            let had =
                flush_plugin_events(&mut editor, &mut modal, &config, &mut grid, &mut services);
            assert!(had, "{keys} caused an event");
        }
        let had = flush_plugin_events(&mut editor, &mut modal, &config, &mut grid, &mut services);
        assert!(!had);

        assert_eq!(
            *log.borrow(),
            [
                EventKind::TextYankPost,
                EventKind::InsertEnter,
                EventKind::InsertLeave
            ]
        );
    }

    #[test]
    fn coalesces_consecutive_resizes_while_preserving_input_order() {
        let raw = vec![
            AppEvent::Resize { cols: 80, rows: 24 },
            AppEvent::Resize {
                cols: 100,
                rows: 30,
            },
            AppEvent::Input(InputEvent::Key(UiKeyEvent::new(
                UiKeyCode::Char('j'),
                UiKeyModifiers::NONE,
            ))),
            AppEvent::Resize {
                cols: 120,
                rows: 40,
            },
            AppEvent::Resize {
                cols: 132,
                rows: 45,
            },
        ];

        let mut out = Vec::new();
        coalesce_events(&raw, &mut out);

        assert_eq!(out.len(), 3);
        assert_eq!(
            out[0],
            AppEvent::Resize {
                cols: 100,
                rows: 30
            }
        );
        assert!(matches!(out[1], AppEvent::Input(InputEvent::Key(_))));
        assert_eq!(
            out[2],
            AppEvent::Resize {
                cols: 132,
                rows: 45
            }
        );
    }

    #[test]
    fn maps_ui_keys_and_ignores_releases() {
        let press = UiKeyEvent::new(UiKeyCode::Char('z'), UiKeyModifiers::CONTROL);
        assert_eq!(map_ui_key_event(press), Some(KeyPress::ctrl('z')));

        let release = UiKeyEvent {
            code: UiKeyCode::Char('z'),
            modifiers: UiKeyModifiers::CONTROL,
            kind: KeyEventKind::Release,
        };
        assert_eq!(map_ui_key_event(release), None);
    }

    #[test]
    fn maps_ctrl_shift_alternate_key_without_collapsing_shift() {
        // Kitty REPORT_ALTERNATE_KEYS `CSI 97:65;6u` arrives from crossterm as Char('A') + CONTROL.
        let csi_alt = UiKeyEvent::new(UiKeyCode::Char('A'), UiKeyModifiers::CONTROL);
        let csi_plain = UiKeyEvent::new(
            UiKeyCode::Char('a'),
            UiKeyModifiers::CONTROL | UiKeyModifiers::SHIFT,
        );
        let expected = KeyPress::new(
            ModalKeyCode::Char('a'),
            ModalKeyModifiers::new(true, true, false),
        );
        assert_eq!(map_ui_key_event(csi_alt), Some(expected));
        assert_eq!(map_ui_key_event(csi_plain), Some(expected));
        assert_ne!(
            map_ui_key_event(csi_alt),
            map_ui_key_event(UiKeyEvent::new(
                UiKeyCode::Char('a'),
                UiKeyModifiers::CONTROL
            ))
        );

        // Alt must be preserved alongside promoted Ctrl+Shift.
        let ctrl_alt_shift = UiKeyEvent::new(
            UiKeyCode::Char('A'),
            UiKeyModifiers::CONTROL | UiKeyModifiers::ALT,
        );
        assert_eq!(
            map_ui_key_event(ctrl_alt_shift),
            Some(KeyPress::new(
                ModalKeyCode::Char('a'),
                ModalKeyModifiers::new(true, true, true),
            ))
        );
    }

    #[test]
    fn rejects_super_and_hyper_modified_keys() {
        let cases = [
            UiKeyEvent::new(UiKeyCode::Char('x'), UiKeyModifiers::SUPER),
            UiKeyEvent::new(UiKeyCode::Char('q'), UiKeyModifiers::HYPER),
            UiKeyEvent::new(
                UiKeyCode::Char('c'),
                UiKeyModifiers::SUPER | UiKeyModifiers::CONTROL,
            ),
            UiKeyEvent::new(UiKeyCode::Enter, UiKeyModifiers::HYPER),
            UiKeyEvent::new(UiKeyCode::Null, UiKeyModifiers::SUPER),
        ];
        for ev in cases {
            assert_eq!(map_ui_key_event(ev), None, "expected None for {ev:?}");
        }
    }

    #[test]
    fn maps_shifted_chars_into_insert_char_actions() {
        let mut editor = EditorState::new();
        editor.open_text("", None);
        let mut modal = ModalEngine::new();
        let ctx = build_scope_context(&editor);

        // Enter Insert mode first.
        let enter_insert =
            map_ui_key_event(UiKeyEvent::new(UiKeyCode::Char('i'), UiKeyModifiers::NONE)).unwrap();
        for act in modal.handle_key(enter_insert, &ctx) {
            modal.execute_action(act, &mut editor).unwrap();
        }
        assert_eq!(modal.mode(), Mode::Insert);

        let inputs = [
            // Kitty REPORT_ALTERNATE_KEYS (shifted glyph resolved, SHIFT cleared)
            (
                UiKeyEvent::new(UiKeyCode::Char('A'), UiKeyModifiers::NONE),
                'A',
            ),
            (
                UiKeyEvent::new(UiKeyCode::Char(':'), UiKeyModifiers::NONE),
                ':',
            ),
            (
                UiKeyEvent::new(UiKeyCode::Char('"'), UiKeyModifiers::NONE),
                '"',
            ),
            (
                UiKeyEvent::new(UiKeyCode::Char('É'), UiKeyModifiers::NONE),
                'É',
            ),
            // Legacy terminal uppercase / shifted symbol with SHIFT flag intact
            (
                UiKeyEvent::new(UiKeyCode::Char('Z'), UiKeyModifiers::SHIFT),
                'Z',
            ),
            (
                UiKeyEvent::new(UiKeyCode::Char('?'), UiKeyModifiers::SHIFT),
                '?',
            ),
        ];

        for (ui_ev, expected_ch) in inputs {
            let kp = map_ui_key_event(ui_ev).expect("key should map");
            let actions = modal.handle_key(kp, &ctx);
            assert_eq!(actions, vec![Action::InsertChar(expected_ch)]);
        }
    }

    #[test]
    fn applies_initial_line_and_column_clamped() {
        let mut editor = EditorState::new();
        editor.open_text("first\nsecond line\nthird\n", None);
        apply_initial_cursor(&mut editor, Some(2), Some(8));
        // Row 1 ("second line"), col 7 ('l') -> char index 6 + 7 = 13
        assert_eq!(editor.cursor(), CharIdx(13));
    }

    #[test]
    fn mouse_click_maps_wrapped_continuation_tabs_and_eol_clamping() {
        // Wrapped continuation after line 0 (20x10 -> gutter=6, text_cols=14)
        let mut editor = EditorState::new();
        editor.open_text("first\n0123456789abcdefghij\n", None);
        sync_viewport(&mut editor, 20, 10);
        // 0-based (col=6, row=2) -> 'e' on line 1 offset 14 -> char idx 6 + 14 = 20
        assert_eq!(
            mouse_click_to_char_idx(6, 2, 20, 10, &editor, Mode::Normal),
            Some(CharIdx(20))
        );
        // Past EOL on line 0 ("first", len 5) clamps to last char 't' (idx 4) in Normal,
        // and to EOL (idx 5) in Insert mode.
        assert_eq!(
            mouse_click_to_char_idx(18, 0, 20, 10, &editor, Mode::Normal),
            Some(CharIdx(4))
        );
        assert_eq!(
            mouse_click_to_char_idx(18, 0, 20, 10, &editor, Mode::Insert),
            Some(CharIdx(5))
        );

        // Tab display-column mapping (40x10 -> gutter=6, tabstop=8 -> 'h' at screen col 14)
        let mut tab_editor = EditorState::new();
        tab_editor.open_text("\thello_world\n", None);
        sync_viewport(&mut tab_editor, 40, 10);
        assert_eq!(
            mouse_click_to_char_idx(14, 0, 40, 10, &tab_editor, Mode::Normal),
            Some(CharIdx(1))
        );
    }

    #[derive(Default)]
    struct MockFrontend {
        cols: u16,
        rows: u16,
        renders: usize,
    }

    impl Frontend for MockFrontend {
        fn size(&self) -> Result<(u16, u16), UiError> {
            Ok((self.cols, self.rows))
        }

        fn poll_event(&mut self, _timeout: Duration) -> Result<Option<InputEvent>, UiError> {
            Ok(None)
        }

        fn render(&mut self, _grid: &CellGrid) -> Result<(), UiError> {
            self.renders += 1;
            Ok(())
        }

        fn invalidate_all(&mut self) {}

        fn suspend_prepare(&mut self) -> Result<(), UiError> {
            Ok(())
        }

        fn resume_rearm(&mut self) -> Result<(), UiError> {
            Ok(())
        }
    }

    #[test]
    fn sync_viewport_updates_all_visible_split_panes() {
        let mut editor = EditorState::new();
        editor.open_text("left pane line\n", None);
        let left_id = editor.active_window_id();
        let right_id = editor.split_active(ruvi_core::layout::SplitAxis::Vertical, true);
        let bottom_id = editor.split_active(ruvi_core::layout::SplitAxis::Horizontal, true);

        sync_viewport(&mut editor, 80, 24);
        assert_eq!(
            editor.last_layout_area(),
            Rect {
                row: 0,
                col: 0,
                width: 80,
                height: 23,
            }
        );

        let left_vp = editor.window(left_id).unwrap().viewport();
        let right_vp = editor.window(right_id).unwrap().viewport();
        let bottom_vp = editor.window(bottom_id).unwrap().viewport();
        assert!(left_vp.0 < 40 && right_vp.0 < 40);
        assert_eq!(left_vp.1, 22);
        assert_eq!(right_vp.1, 10);
        assert_eq!(bottom_vp.1, 10);
    }

    #[test]
    fn render_frame_projects_visual_selection_highlight_and_clears_on_exit() {
        let mut editor = EditorState::new();
        editor.open_text("hello world\n", None);
        let mut modal = ModalEngine::new();
        let ctx = build_scope_context(&editor);
        let theme = builtin_catppuccin_mocha(true);
        let mut grid = CellGrid::new(40, 10);
        let mut frontend = MockFrontend {
            cols: 40,
            rows: 10,
            renders: 0,
        };

        // Enter Visual Char mode and select "hel".
        for kp in [
            KeyPress::char('v'),
            KeyPress::char('l'),
            KeyPress::char('l'),
        ] {
            for act in modal.handle_key(kp, &ctx) {
                modal.execute_action(act, &mut editor).unwrap();
            }
        }
        render_frame(&mut editor, &modal, &theme, &mut grid, &mut frontend).unwrap();
        assert_eq!(frontend.renders, 1);
        assert!(editor.visual_selection().is_some());
        // Gutter is 6 columns (`2 sign + 4 number`), so row 0 cols 6..9 hold "hel".
        assert_eq!(grid.get(0, 6).unwrap().bg, theme.visual_bg);
        assert_eq!(grid.get(0, 8).unwrap().bg, theme.visual_bg);
        assert_ne!(grid.get(0, 9).unwrap().bg, theme.visual_bg);

        // Exit Visual mode -> snapshot visual_selection clears on next render.
        for act in modal.handle_key(
            KeyPress::new(ModalKeyCode::Esc, ModalKeyModifiers::NONE),
            &ctx,
        ) {
            modal.execute_action(act, &mut editor).unwrap();
        }
        render_frame(&mut editor, &modal, &theme, &mut grid, &mut frontend).unwrap();
        assert!(editor.visual_selection().is_none());
        assert_ne!(grid.get(0, 6).unwrap().bg, theme.visual_bg);
    }

    /// Mouse step for the drag-select tests: `(kind, col, row)`.
    type MouseStep = (MouseKind, u16, u16);

    /// Runs `keys` then `steps` against "hello world\nsecond line here\nthird\n" in a
    /// 40x10 grid and returns `(mode, visual anchor, cursor)`.
    ///
    /// Expected values in the callers were checked against Neovim 0.9.5 with `mouse=a`
    /// (`nvim_input_mouse` on an attached 40x10 UI); ruvi columns are shifted by the
    /// 6-column gutter.
    fn run_mouse_steps(keys: &str, steps: &[MouseStep]) -> (Mode, Option<usize>, usize) {
        let mut editor = EditorState::new();
        editor.open_text("hello world\nsecond line here\nthird\n", None);
        let mut modal = ModalEngine::new();
        let grid = CellGrid::new(40, 10);
        sync_viewport(&mut editor, 40, 10);
        for ch in keys.chars() {
            let ctx = build_scope_context(&editor);
            for act in modal.handle_key(KeyPress::char(ch), &ctx) {
                modal.execute_action(act, &mut editor).unwrap();
            }
        }
        for &(kind, column, row) in steps {
            handle_mouse_event(
                MouseEvent {
                    kind,
                    column,
                    row,
                    modifiers: UiKeyModifiers::NONE,
                },
                &mut editor,
                &mut modal,
                &grid,
            );
        }
        let anchor = modal.visual_selection_snapshot(&editor).map(|v| v.anchor.0);
        (modal.mode(), anchor, editor.cursor().0)
    }

    const PRESS: MouseKind = MouseKind::Down(MouseButton::Left);
    const DRAG: MouseKind = MouseKind::Drag(MouseButton::Left);
    const RELEASE: MouseKind = MouseKind::Up(MouseButton::Left);

    #[test]
    fn mouse_drag_starts_charwise_visual_like_nvim() {
        let visual = Mode::Visual(ruvi_modal::VisualKind::Char);
        // nvim: press (0,2) drag (1,4) -> v, anchor 1:3, cursor 2:5.
        assert_eq!(
            run_mouse_steps("", &[(PRESS, 8, 0), (DRAG, 10, 1), (RELEASE, 10, 1)]),
            (visual, Some(2), 16)
        );
        // nvim: press (1,6) drag (0,1) -> backwards selection, anchor 2:7, cursor 1:2.
        assert_eq!(
            run_mouse_steps("", &[(PRESS, 12, 1), (DRAG, 7, 0)]),
            (visual, Some(18), 1)
        );
        // nvim: dragging past the end of "third" lands on its line break (3:6).
        assert_eq!(
            run_mouse_steps("", &[(PRESS, 7, 2), (DRAG, 26, 2)]),
            (visual, Some(30), 34)
        );
        // nvim: from Insert mode a drag also selects, anchored at the press.
        assert_eq!(
            run_mouse_steps("i", &[(PRESS, 8, 0), (DRAG, 10, 1)]),
            (visual, Some(2), 16)
        );
        // nvim: a drag that stays in the pressed cell does not start Visual mode.
        assert_eq!(
            run_mouse_steps("", &[(PRESS, 8, 0), (DRAG, 8, 0), (RELEASE, 8, 0)]),
            (Mode::Normal, None, 2)
        );
    }

    #[test]
    fn clicking_the_fold_marker_toggles_the_fold() {
        let mut editor = EditorState::new();
        let mut opts = editor.active_window().options.clone();
        opts.foldcolumn = true;
        editor.set_window_options(opts);
        editor.open_text("a\n  b {\n    c\n  }\nd\n", None);
        editor.close_fold_range(1, 3);
        let mut modal = ModalEngine::new();
        let grid = CellGrid::new(40, 10);
        sync_viewport(&mut editor, 40, 10);
        let click = |editor: &mut EditorState, modal: &mut ModalEngine, column, row| {
            handle_mouse_event(
                MouseEvent {
                    kind: PRESS,
                    column,
                    row,
                    modifiers: UiKeyModifiers::NONE,
                },
                editor,
                modal,
                &grid,
            )
        };
        // The fold line is screen row 1; its marker follows the sign column
        // (2) and the line numbers (4): column 6.
        assert!(!editor.closed_folds().is_empty());
        assert!(click(&mut editor, &mut modal, 6, 1));
        assert!(editor.closed_folds().is_empty());
        assert_eq!(
            editor.cursor().0,
            0,
            "a marker click does not move the cursor"
        );
        // Without a grammar the opened fold can't be closed again by click,
        // so a click on a row without a fold start just places the cursor.
        click(&mut editor, &mut modal, 0, 2);
        assert_eq!(editor.cursor_row_byte_col().0.0, 2);
    }

    #[test]
    fn mouse_click_in_same_window_ends_visual_like_nvim() {
        // nvim: after a drag selection, a plain click returns to Normal at 3:2.
        assert_eq!(
            run_mouse_steps(
                "",
                &[
                    (PRESS, 8, 0),
                    (DRAG, 10, 1),
                    (RELEASE, 10, 1),
                    (PRESS, 7, 2),
                    (RELEASE, 7, 2)
                ]
            ),
            (Mode::Normal, None, 30)
        );
        // nvim: `vj` then click (0,4) -> Normal at 1:5.
        assert_eq!(
            run_mouse_steps("vj", &[(PRESS, 10, 0), (RELEASE, 10, 0)]),
            (Mode::Normal, None, 4)
        );
    }

    #[test]
    fn mouse_click_switches_splits_exits_visual_and_maps_coordinates() {
        let mut editor = EditorState::new();
        editor.open_text("left_alpha\nleft_beta\n", None);
        let left_win = editor.active_window_id();
        let right_win = editor.split_active(ruvi_core::layout::SplitAxis::Vertical, true);
        editor.open_text("right_one\nright_two\n", None);

        let mut modal = ModalEngine::new();
        let grid = CellGrid::new(40, 10);
        sync_viewport(&mut editor, 40, 10);

        // Start Visual mode in right split (`right_win`).
        let ctx = build_scope_context(&editor);
        for act in modal.handle_key(KeyPress::char('v'), &ctx) {
            modal.execute_action(act, &mut editor).unwrap();
        }
        assert!(modal.mode().is_visual());

        // Left pane is col 0..19 (gutter 6 -> text starts at col 6).
        // Click row 1, col 8 in left pane -> focuses left_win, exits Visual mode, lands on "left_beta"[2] = 'f'.
        let changed = handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column: 8,
                row: 1,
                modifiers: UiKeyModifiers::NONE,
            },
            &mut editor,
            &mut modal,
            &grid,
        );
        assert!(changed);
        assert_eq!(editor.active_window_id(), left_win);
        assert_eq!(modal.mode(), Mode::Normal);
        // "left_alpha\n" = 11 chars + 2 = CharIdx(13)
        assert_eq!(editor.cursor(), CharIdx(13));
        assert_ne!(left_win, right_win);
    }

    #[test]
    fn mouse_click_switches_tabs_and_exits_visual_mode() {
        let mut editor = EditorState::new();
        editor.open_text("tab1_text\n", None);
        let tab1 = editor.active_tab_id();
        let tab2 = editor.new_tab();
        editor.open_text("tab2_text\n", None);
        assert_eq!(editor.active_tab_id(), tab2);

        let mut modal = ModalEngine::new();
        let grid = CellGrid::new(40, 10);
        sync_viewport(&mut editor, 40, 10);

        let ctx = build_scope_context(&editor);
        for act in modal.handle_key(KeyPress::char('v'), &ctx) {
            modal.execute_action(act, &mut editor).unwrap();
        }
        assert!(modal.mode().is_visual());

        // Click on Tab 1 label at row 0, col 1.
        let switched = handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column: 1,
                row: 0,
                modifiers: UiKeyModifiers::NONE,
            },
            &mut editor,
            &mut modal,
            &grid,
        );
        assert!(switched);
        assert_eq!(editor.active_tab_id(), tab1);
        assert_eq!(modal.mode(), Mode::Normal);
    }

    #[test]
    fn mouse_click_respects_diff_filler_rows() {
        let mut editor = EditorState::new();
        editor.open_text("same\nbottom\n", None);
        let left_win = editor.active_window_id();
        let right_win = editor.split_active(ruvi_core::layout::SplitAxis::Vertical, true);
        editor.open_text("same\ninserted1\ninserted2\nbottom\n", None);
        editor.enable_diff_pair(left_win, right_win);

        let mut modal = ModalEngine::new();
        let grid = CellGrid::new(40, 10);
        sync_viewport(&mut editor, 40, 10);

        // Left pane renders:
        // row 0: "same" (buffer row 0)
        // row 1: filler "---"
        // row 2: filler "---"
        // row 3: "bottom" (buffer row 1)
        // Clicking filler row 1 focuses left_win without moving cursor to "bottom".
        editor.focus_window(left_win);
        editor.set_cursor(CharIdx(0));
        let filler_click = handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column: 7,
                row: 1,
                modifiers: UiKeyModifiers::NONE,
            },
            &mut editor,
            &mut modal,
            &grid,
        );
        assert!(!filler_click);
        assert_eq!(editor.cursor(), CharIdx(0));

        // Clicking row 3 col 7 lands on "bottom"[1] = 'o' (char idx 5 + 1 = 6).
        let bottom_click = handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column: 7,
                row: 3,
                modifiers: UiKeyModifiers::NONE,
            },
            &mut editor,
            &mut modal,
            &grid,
        );
        assert!(bottom_click);
        assert_eq!(editor.cursor(), CharIdx(6));
    }

    #[test]
    fn mouse_wheel_scrolls_hovered_window_and_syncs_scrollbind() {
        let mut editor = EditorState::new();
        let lines: String = (0..30).map(|i| format!("line {i}\n")).collect();
        editor.open_text(&lines, None);
        let left_win = editor.active_window_id();
        let right_win = editor.split_active(ruvi_core::layout::SplitAxis::Vertical, true);
        editor.open_text(&lines, None);
        editor.set_window_scrollbind(left_win, true);
        editor.set_window_scrollbind(right_win, true);

        let mut modal = ModalEngine::new();
        let grid = CellGrid::new(40, 10);
        sync_viewport(&mut editor, 40, 10);

        // Active window is right_win, but mouse wheel is over left_win (col=2, row=2).
        let scrolled = handle_mouse_event(
            MouseEvent {
                kind: MouseKind::ScrollDown,
                column: 2,
                row: 2,
                modifiers: UiKeyModifiers::NONE,
            },
            &mut editor,
            &mut modal,
            &grid,
        );
        assert!(scrolled);
        assert_eq!(editor.active_window_id(), right_win);
        assert_eq!(
            editor.window(left_win).unwrap().top_visual_row,
            VisualRow(3)
        );
        assert_eq!(
            editor.window(right_win).unwrap().top_visual_row,
            VisualRow(3)
        );
    }
}
