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
pub mod features;
pub mod file_index;
pub mod grammars;
pub mod grep;
pub mod help;
pub mod keymaps;
pub mod lsp;
pub mod packages;
pub mod plugin;
pub mod sandbox_exec;
pub mod servers;
pub mod theme;

mod app;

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

use crate::app::actions::{
    apply_host_requests, execute_actions, flush_plugin_events, note_key_hints, note_mode_change,
};
use crate::app::buffers::{
    on_buffer_saved, persist_state_on_exit, process_watcher_events, sync_buffer_services,
};
use crate::app::input::{coalesce_events, input_to_app_event, map_ui_key_event};
use crate::app::mouse::{handle_mouse_event, rect_contains, window_click_to_char_idx};
use crate::app::services::{externals_tick, init_post_frame1_services, lsp_tick};
use crate::cli::ParsedCli;
use crate::clipboard::OsClipboard;
use crate::config::{RuviConfig, TrustedRoots, XdgPaths, init_tracing};
use crate::external_plugins::views::{self as plugin_views, PluginViews};
use crate::features::{FileTree, WhichKey, file_tree, which_key};
use crate::plugin::{EventKind, HostRequest, PluginEvent, PluginHost};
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
    /// language server Ruvi cannot install).
    StatusMessage(String),
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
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

    let stdin_bytes = if std::io::stdin().is_terminal() {
        None
    } else {
        let mut buf = Vec::new();
        if let Err(err) = std::io::stdin().lock().read_to_end(&mut buf) {
            eprintln!("ruvi: failed to read stdin: {err}");
            std::process::exit(1);
        }
        Some(buf)
    };

    let code = match run(&parsed_cli, stdin_bytes) {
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

struct RuntimeServices {
    xdg_paths: Option<XdgPaths>,
    persistence: Option<PersistencePaths>,
    persistent_state: PersistentState,
    watcher: Option<FileWatcher>,
    plugins: PluginHost,
    /// Installed external plugins (`[plugins.<name>]`); `None` when there are none.
    externals: Option<external_plugins::Externals>,
    /// Lifecycle events waiting for [`flush_plugin_events`].
    plugin_events: Vec<PluginEvent>,
    /// Key hints last sent to the plugins, to send only changes.
    key_hints: Option<KeyHints>,
    theme: UiTheme,
    known_buffers: BTreeMap<BufferId, Option<PathBuf>>,
    ec_applied: BTreeSet<BufferId>,
    /// Keeps language servers in step with the open files (`lsp = false` turns it off).
    lsp: Option<lsp::sync::LspSync>,
    /// The file tree's popup id, when the tree is on (names its keymap context).
    tree_float: Option<FloatId>,
    /// Who the choice dialog on screen belongs to.
    dialog: app::dialog::DialogState,
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn run(parsed_cli: &ParsedCli, stdin_bytes: Option<Vec<u8>>) -> Result<i32, UiError> {
    let (xdg_paths, config, ui_theme, trusted_roots, config_error) =
        if let Ok(paths) = XdgPaths::resolve() {
            let _ = init_tracing(&paths);
            let (cfg, config_error) = RuviConfig::load_reporting(&paths);
            let theme =
                load_theme_or_default(&cfg.theme, &paths.themes_dir(), cfg.transparent_background);
            let trust = TrustedRoots::load_or_default(&paths);
            (Some(paths), cfg, theme, trust, config_error)
        } else {
            let cfg = RuviConfig::default();
            let theme = builtin_catppuccin_mocha(cfg.transparent_background);
            (None, cfg, theme, TrustedRoots::default(), None)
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

    let mut startup_error = config_error;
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

    modal.set_status_message(startup_error.clone());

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
        parsed_cli,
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
        let wake_tx = event_tx.clone();
        let wake: ruvi_protocols::lsp::sync::Waker = Arc::new(move || {
            // A full queue already holds a wakeup.
            let _ = wake_tx.try_send(AppEvent::Tick);
        });
        services.lsp = lsp::sync::LspSync::start(paths, trusted_roots, &config.lsp_progress, wake);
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
            Some(&services),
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
                        Ok(None) => {}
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
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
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
            .and_then(ruvi_core::watcher::FileWatcher::next_debounce_deadline)
            .map(|dl| dl.saturating_duration_since(now));
        let syntax_wait = editor.syntax_pending().then_some(SYNTAX_RETRY_DELAY);
        let yank_wait = editor
            .yank_flash_deadline()
            .map(|dl| dl.saturating_duration_since(now));
        let progress_wait = services
            .lsp
            .as_ref()
            .and_then(|lsp| lsp.progress_deadline(now))
            .map(|dl| dl.saturating_duration_since(now));
        let wait_timeout = [
            pending_wait,
            watcher_wait,
            syntax_wait,
            hold_wait,
            yank_wait,
            progress_wait,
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
                    Some(&*services),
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
                            } else if editor.dialog().is_some() {
                                // The dialog blocks the editor: it takes every key.
                                if let Some(input) = app::dialog::input_for_key(kp) {
                                    needs_redraw |=
                                        app::dialog::feed(input, editor, modal, services);
                                }
                            } else if let Some(redraw) =
                                app::plugin_ui::key(kp, editor, modal, services)
                            {
                                needs_redraw |= redraw;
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
                        if app::plugin_ui::editor_takes_paste(&text, editor, services) {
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
                        } else if let Some(dialog) = editor.dialog() {
                            // The dialog blocks the editor: it takes every click.
                            if let Some(input) = app::dialog::input_for_mouse(
                                dialog,
                                mouse,
                                grid.width(),
                                grid.height(),
                            ) {
                                needs_redraw |= app::dialog::feed(input, editor, modal, services);
                            }
                        } else if app::plugin_ui::mouse(
                            mouse,
                            editor,
                            (grid.width(), grid.height()),
                            services,
                        ) {
                            needs_redraw = true;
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
                Some(&*services),
            )?;
        }

        if !tty_permit_held && permit_tx.try_send(()).is_ok() {
            tty_permit_held = true;
        }
    }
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
    overlay: Option<&RuntimeServices>,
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
    if let Some(services) = overlay {
        app::plugin_ui::render(services, editor, grid, theme);
    }
    frontend.render(grid)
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
mod tests;
