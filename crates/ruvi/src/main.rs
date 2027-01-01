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
pub mod debugger;
mod debuggers;
pub mod external_plugins;
pub mod features;
pub mod file_index;
pub mod grammars;
pub mod grep;
mod health;
pub mod help;
mod ignore_rules;
pub mod images;
pub mod keymaps;
mod latest_job;
pub mod lsp;
mod package_commands;
pub mod packages;
mod path_completion;
pub mod plugin;
pub mod sandbox_exec;
pub mod servers;
pub mod service;
pub mod services_process;
pub mod theme;

mod app;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferRow, CharIdx, DisplayCol, VisualRow};
use ruvi_core::editor::FloatId;
use ruvi_core::editor::{
    BufferId, EditorState, GlobalMark, MemoryClipboard, WindowId, WindowState,
};
use ruvi_core::guess_indent::{apply_guessed_indent, guess_buffer_indent};
use ruvi_core::layout::{Rect, SplitAxis};
use ruvi_core::persistence::{
    PersistedGlobalMark, PersistencePaths, PersistentState, load_undo_file, save_undo_file,
};
use ruvi_core::placement::{WindowKind, WindowOpen};
use ruvi_core::project::{
    apply_editorconfig, detect_project_root, find_git_dir, resolve_editorconfig,
};
use ruvi_core::registers::{RegisterEntry, RegisterKind};
use ruvi_core::statusline::read_git_head;
use ruvi_core::treesitter::GrammarRegistry;
use ruvi_core::watcher::{
    DEFAULT_DEBOUNCE, FileChangeDecision, FileWatcher, WatchEvent, evaluate_external_change,
    normalize_watch_path,
};
use ruvi_modal::{
    Action, DispatchOutcome, KeyCode as ModalKeyCode, KeyHints, KeyModifiers as ModalKeyModifiers,
    KeyPress, ModalEngine, Mode, ScopeContext,
};
use ruvi_tui::tui::{TerminalFrontend, send_sigtstp};
use ruvi_tui::ui::{
    CellGrid, Frontend, InputEvent, KeyCode as UiKeyCode, KeyEvent as UiKeyEvent, KeyEventKind,
    KeyModifiers as UiKeyModifiers, MouseButton, MouseEvent, MouseKind, UiError, UiTheme,
    fold_marker_offset, gutter_parts, gutter_width, render_snapshot_with_panel, tabline_hit_test,
    tabline_tab_close_hit,
};

use crate::app::actions::{
    apply_host_requests, execute_actions, flush_plugin_events, note_key_hints, note_mode_change,
};
use crate::app::buffers::{on_buffer_saved, process_watcher_events, sync_buffer_services};
use crate::app::input::{
    build_scope_context, coalesce_events, input_to_app_event, map_ui_key_event,
};
use crate::app::input_permits::InputPermits;
use crate::app::messages::PromptOutcome;
use crate::app::mouse::{handle_mouse_event, rect_contains, window_click_to_char_idx};
use crate::app::render::render_frame_with_tree;
use crate::app::services::{background_event, grammar_registry, init_post_frame1_services};
use crate::cli::ParsedCli;
use crate::clipboard::OsClipboard;
use crate::config::{RuviConfig, TrustedRoots, XdgPaths, init_logging};
use crate::external_plugins::views::{self as plugin_views, PluginViews};
use crate::features::{FileTree, WhichKey, file_tree, which_key};
use crate::plugin::{EventKind, HostRequest, PluginEvent, PluginHost};

const IDLE_POLL_TIMEOUT: Duration = Duration::from_secs(3600);
const MAX_BURST_EVENTS: usize = 256;
/// Columns and rows for a terminal that doesn't tell its size, such as a serial line.
const FALLBACK_TERM_SIZE: (u16, u16) = (80, 24);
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
    /// The terminal closed, or the system asked Ruvi to end.
    End,
    /// Explicit full-frame redraw request.
    Redraw,
    /// Filesystem watcher wakeup notification.
    WatcherWake,
    /// Grammar packages were installed in the background; re-detect languages.
    GrammarsChanged,
    /// A language server was installed, updated, removed or rolled back;
    /// attach (or detach) the open files.
    ServersChanged,
    /// The background sync installed these plugins; load them (decision 0019).
    PluginsInstalled(Vec<String>),
    /// A message from a background job, shown on the command line (e.g. a
    /// language server Ruvi cannot install).
    StatusMessage(String),
    /// A review was sent to GitHub, or it wasn't.
    ReviewSent(Box<external_plugins::review_pull::SendEnd>),
    /// Background `Cargo.toml` manifest scan completed for a review root.
    ReviewManifestsScanned(Box<external_plugins::manifest_cache::ManifestScanResult>),
    /// The code of a pull request arrived, or it didn't.
    PullRequest(Arc<app::pull_read::Fetched>),
    /// Progress update for the shared bottom-right progress overlay.
    Progress(ruvi_protocols::lsp::progress::ProgressEvent),
    /// A foreground shell command (`:!`, `:[range]!`, `:r !`) finished running.
    ProgramFinished {
        /// Identifier matching the in-flight foreground program run.
        id: u64,
        /// Captured output and exit status, or a start/wait error.
        result: Result<ruvi_modal::ex_run::ProgramOutput, String>,
    },
}

fn main() {
    // A helper mode, such as the sandbox trampoline, runs before anything
    // else: it must not parse the program's arguments, read config or touch
    // the terminal.
    if let Some(code) = cli::run_as_helper(std::env::args_os().skip(1)) {
        std::process::exit(code);
    }

    // Parse CLI flags (--help / --version) BEFORE checking stdout TTY so
    // `ruvi --help | cat` and `ruvi --version | cat` succeed cleanly.
    let parsed_cli = cli::parse_cli();

    if let Some(code) = package_commands::run(&parsed_cli) {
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
    app::end_request::leave_nothing();

    if code != 0 {
        std::process::exit(code);
    }
}

struct RuntimeServices {
    xdg_paths: Option<XdgPaths>,
    persistence: Option<PersistencePaths>,
    /// Copies of unsaved changes, to recover them after a crash.
    recovery: app::recovery::Recovery,
    persistent_state: PersistentState,
    /// Which of it stays on disk (`[history]`).
    history: app::history::History,
    watcher: Option<FileWatcher>,
    git_signs: ruvi_core::git_signs::GitSignsWorker,
    plugins: PluginHost,
    /// Installed external plugins (`[plugin.<name>]`); `None` when there are none.
    externals: Option<external_plugins::Externals>,
    /// Lifecycle events waiting for [`flush_plugin_events`].
    plugin_events: Vec<PluginEvent>,
    /// Key hints last sent to the plugins, to send only changes.
    key_hints: Option<KeyHints>,
    theme: app::theme_choice::Themes,
    known_buffers: BTreeMap<BufferId, Option<PathBuf>>,
    ec_applied: BTreeSet<BufferId>,
    /// The buffer noted last, to keep the recent files in order.
    last_used: app::recent::LastUsed,
    /// Says when the language of a file isn't installed.
    missing_language: app::missing_language::MissingLanguage,
    /// Keeps language servers in step with the open files (`lsp = false` turns it off).
    lsp: Option<lsp::sync::LspSync>,
    pending_save: Option<app::pending_save::PendingSave>,
    auto_save: app::auto_save::AutoSave,
    /// The text of a pull request that the user edits.
    pull_text: Option<app::pull_text::Editing>,
    /// Foreground shell command (`:!`, `:[range]!`, `:r !`) running on a worker thread.
    programs: app::programs::ProgramState,
    /// Shared bottom-right progress overlay for LSP servers and package jobs.
    progress: lsp::progress::ProgressOverlay,
    /// The file tree's popup id, when the tree is on (names its keymap context).
    tree_float: Option<FloatId>,
    /// Who the choice dialog on screen belongs to.
    dialog: app::dialog::DialogState,
    /// Keeps typing from answering a question that opens by itself.
    questions: app::questions::Questions,
    /// Copies what the user chose to copy in a window.
    copier: app::copy::Copier,
    /// Loads the plugins the background sync installs after startup.
    late_plugins: app::late_plugins::PluginLoader,
    /// What a `config.toml` reload needs from startup.
    config_reload: app::reload::ConfigReload,
    /// Sender to wake the event loop from newly spawned background jobs.
    event_tx: mpsc::SyncSender<AppEvent>,
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn run(parsed_cli: &ParsedCli, stdin_bytes: Option<Vec<u8>>) -> Result<i32, UiError> {
    let (xdg_paths, mut config, ui_theme, trusted_roots, config_error) =
        if let Ok(paths) = XdgPaths::resolve() {
            let _ = init_logging(&paths);
            let (cfg, theme, error) = RuviConfig::load_with_theme(&paths);
            let trust = TrustedRoots::load_or_default(&paths);
            (Some(paths), cfg, theme, trust, error)
        } else {
            let cfg = RuviConfig::default();
            let theme = theme::builtin_theme_or_default(&cfg.theme, cfg.transparent_background);
            (None, cfg, theme, TrustedRoots::default(), None)
        };

    // Start with zero-cost MemoryClipboard; swap in lazy OsClipboard only after Frame 1.
    let mut editor =
        EditorState::with_options(config.to_window_options(), Box::new(MemoryClipboard::new()));
    let mut modal = ModalEngine::with_leaders(config.leaders());
    app::reload::apply_live(&config, &mut editor, &mut modal);

    let mut startup_error = config_error;
    if let Some(bytes) = stdin_bytes {
        editor.open_bytes(&bytes, None);
    }

    let mut first_file_id = None;
    for target in &parsed_cli.files {
        match editor.open_file(&target.path) {
            Ok(id) => {
                // Named on the command line, so not just looked at.
                let _ = editor.pin(id);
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
        editor.go_to_buffer(first_id);
    }

    let (init_line, init_col) = parsed_cli.primary_cursor();
    apply_initial_cursor(&mut editor, init_line, init_col);

    modal.set_status_message(startup_error.or_else(|| editor.active_buffer().guard_warning()));

    let mut frontend = TerminalFrontend::new()?;
    let (term_cols, term_rows) = frontend.size().unwrap_or(FALLBACK_TERM_SIZE);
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
    let (permits, permit_rx) = InputPermits::new();
    modal.set_interrupt_source(Arc::clone(&permits) as _);
    let tty_stop = Arc::new(AtomicBool::new(false));

    let mut services = init_post_frame1_services(
        parsed_cli,
        xdg_paths,
        ui_theme,
        &config,
        &mut editor,
        &mut modal,
        event_tx.clone(),
        (grid.width(), grid.height()),
    );
    if config.lsp
        && let Some(paths) = services.xdg_paths.clone()
    {
        let wake_tx = event_tx.clone();
        let wake: ruvi_protocols::lsp::sync::Waker = Arc::new(move || {
            // A full queue already holds a wakeup.
            let _ = wake_tx.try_send(AppEvent::Tick);
        });
        services.lsp = lsp::sync::LspSync::start(paths, trusted_roots, config.have_nerd_font, wake);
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
            packages::WhenBusy::Skip,
            event_tx.clone(),
            app::package_events::sync_events(),
        );
    }

    if has_grammars
        || services.plugins.has_focus()
        || editor.dialog().is_some()
        || viewports_need_sync(&editor, grid.width(), grid.height())
    {
        render_frame_with_tree(
            &mut editor,
            &modal,
            services.theme.current(),
            &mut grid,
            &mut frontend,
            Some(&services),
        )?;
    }

    app::end_request::watch(event_tx.clone());
    let input = frontend.input_reader();
    let tty_tx = event_tx;
    let tty_stop_flag = Arc::clone(&tty_stop);
    let tty_permits = Arc::clone(&permits);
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
                    match input.poll(IDLE_POLL_TIMEOUT) {
                        Ok(Some(ev)) => {
                            tty_permits.note_read(&ev);
                            let app_ev = input_to_app_event(ev);
                            if tty_tx.try_send(app_ev.clone()).is_err()
                                && tty_tx.send(app_ev).is_err()
                            {
                                return;
                            }
                            break;
                        }
                        Ok(None) => {}
                        Err(_) => {
                            let _ = tty_tx.send(AppEvent::End);
                            return;
                        }
                    }
                }
            }
        });

    let exit_code = event_loop(
        &mut editor,
        &mut modal,
        &mut config,
        &mut grid,
        &mut frontend,
        &mut services,
        &event_rx,
        &permits,
    );
    if exit_code.is_err() {
        services.recovery.write_now(&editor, config.swapfile);
    }
    app::programs::cancel_pending(&mut services);
    app::pending_save::finish(&mut editor, &mut modal, &config, &mut grid, &mut services);

    tty_stop.store(true, Ordering::SeqCst);
    permits.close();
    drop(frontend);
    exit_code
}

#[expect(clippy::too_many_arguments, reason = "borrows runtime subsystems")]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn event_loop(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &mut RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut TerminalFrontend,
    services: &mut RuntimeServices,
    event_rx: &mpsc::Receiver<AppEvent>,
    permits: &InputPermits,
) -> Result<i32, UiError> {
    let mut raw_burst: Vec<AppEvent> = Vec::with_capacity(32);
    let mut coalesced: Vec<AppEvent> = Vec::with_capacity(32);
    permits.grant();
    let mut tty_permit_held = true;
    let mut cursor_hold_fired = false;
    let mut last_mode = modal.mode();
    // The first turn waits for nothing: a question may be due already.
    let mut first_turn = Some(Duration::ZERO);

    loop {
        raw_burst.clear();
        coalesced.clear();

        let now = Instant::now();
        let hold_armed = !cursor_hold_fired
            && !services.programs.is_running()
            && matches!(modal.mode(), Mode::Normal)
            && services.plugins.wants(EventKind::CursorHold);
        let updatetime = Duration::from_millis(config.updatetime);
        let hold_wait = hold_armed.then(|| services.questions.idle_in(updatetime, now));
        let pending_wait = modal.pending_timeout();
        let watcher_wait = services
            .watcher
            .as_ref()
            .and_then(ruvi_core::watcher::FileWatcher::next_debounce_deadline)
            .map(|dl| dl.saturating_duration_since(now));
        let syntax_wait = editor.syntax_pending().then_some(SYNTAX_RETRY_DELAY);
        let animation_wait = app::plugin_ui::animation_wait(editor, services, now);
        let progress_wait = services
            .progress
            .deadline(now)
            .map(|dl| dl.saturating_duration_since(now));
        let view_wait = services
            .lsp
            .as_ref()
            .and_then(|lsp| lsp.next_view_wait(modal.mode() == Mode::Insert, now));
        let wait_timeout = [
            first_turn.take(),
            pending_wait,
            watcher_wait,
            syntax_wait,
            hold_wait,
            animation_wait,
            progress_wait,
            view_wait,
            app::pending_save::wait(services, now),
            app::auto_save::wait(editor, modal, config, services, now),
            services.lsp.as_ref().and_then(|lsp| lsp.accept_wait(now)),
            services.lsp.as_ref().and_then(|lsp| lsp.word_wait(now)),
            services.questions.wait(now),
            services.recovery.wait(now),
            debugger::wait(&services.plugins, now),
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

            coalesce_events(&raw_burst, &mut coalesced);

            for event in coalesced.drain(..) {
                if let AppEvent::Input(input) = &event {
                    needs_redraw |= app::mouse::leave_tab(input, editor);
                }
                match event {
                    AppEvent::Resize { cols, rows } => {
                        app::services::apply_resize(editor, grid, frontend, services, cols, rows);
                        needs_redraw = true;
                    }
                    AppEvent::End => {
                        return Ok(app::end_request::finish(editor, modal, config, services));
                    }
                    AppEvent::Redraw | AppEvent::Tick => {
                        needs_redraw = true;
                    }
                    AppEvent::WatcherWake => {
                        if process_watcher_events(editor, modal, config, frontend, services) {
                            needs_redraw = true;
                        }
                    }
                    AppEvent::GrammarsChanged
                    | AppEvent::ServersChanged
                    | AppEvent::PluginsInstalled(_)
                    | AppEvent::StatusMessage(_)
                    | AppEvent::ReviewSent(_)
                    | AppEvent::ReviewManifestsScanned(_)
                    | AppEvent::PullRequest(_)
                    | AppEvent::Progress(_) => {
                        needs_redraw |= background_event(event, editor, modal, config, services);
                    }
                    AppEvent::ProgramFinished { id, result } => {
                        needs_redraw |= app::programs::finish(
                            id, result, editor, modal, config, grid, frontend, services,
                        );
                    }
                    AppEvent::Input(input) if services.programs.is_running() => {
                        needs_redraw |=
                            app::programs::handle_input(&input, editor, grid, frontend, services);
                    }
                    AppEvent::Input(input) => match input {
                        InputEvent::Key(key_ev) => {
                            if let Some(kp) = map_ui_key_event(key_ev) {
                                let asked = editor.dialog().is_some();
                                let answer = services.questions.answer(kp, asked);
                                cursor_hold_fired = false;
                                editor.skip_preview_word();
                                let term = (grid.width(), grid.height());
                                let prompt = app::messages::key(kp, editor, modal, term);
                                needs_redraw |= prompt != PromptOutcome::NoPrompt;
                                if prompt == PromptOutcome::Took {
                                    // The prompt under a long message took the key.
                                } else if asked {
                                    // The dialog blocks the editor: it takes every key.
                                    if let Some(input) = answer {
                                        needs_redraw |= app::dialog::feed(
                                            input, editor, modal, config, services,
                                        );
                                    }
                                } else if let Some(redraw) = services
                                    .lsp
                                    .as_mut()
                                    .and_then(|lsp| lsp.menu_key(editor, modal, kp))
                                {
                                    needs_redraw |= redraw;
                                } else if let Some(redraw) =
                                    app::plugin_ui::key(kp, editor, modal, services)
                                {
                                    needs_redraw |= redraw;
                                } else if services.plugins.get_mut::<WhichKey>().is_some_and(|wk| {
                                    wk.scroll_key(kp, which_key::Screen::of(grid))
                                }) {
                                    needs_redraw = true;
                                } else if !app::questions::window_takes_input(services) {
                                    // Likely typed for something else.
                                } else if let Some(requests) =
                                    services
                                        .plugins
                                        .handle_key(kp, editor, modal.registry(), term)
                                {
                                    apply_host_requests(
                                        requests, editor, modal, config, grid, services,
                                    );
                                    needs_redraw = true;
                                } else if app::cursor_float::handle_key(kp, editor, modal, grid) {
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
                            }
                            needs_redraw = true;
                        }
                        InputEvent::Mouse(mouse) => {
                            if !config.mouse {
                                // `mouse` disabled: ignore all mouse input.
                            } else if let Some(dialog) = editor.dialog() {
                                // The dialog blocks the editor: it takes every click.
                                let (cols, rows) = (grid.width(), grid.height());
                                let input = app::dialog::input_for_mouse(dialog, mouse, cols, rows);
                                if let Some(input) = services.questions.click(input) {
                                    needs_redraw |=
                                        app::dialog::feed(input, editor, modal, config, services);
                                }
                            } else if services
                                .plugins
                                .get_mut::<WhichKey>()
                                .is_some_and(|wk| wk.wheel(mouse, which_key::Screen::of(grid)))
                            {
                                needs_redraw = true;
                            } else if let Some(redraw) =
                                app::side_panel::mouse(mouse, editor, modal, config, grid, services)
                            {
                                needs_redraw |= redraw;
                            } else if app::plugin_ui::mouse(mouse, editor, grid, services)
                                || debugger::mouse(mouse, editor, modal, config, grid, services)
                            {
                                needs_redraw = true;
                            } else if services.plugins.has_focus() {
                                let term = (grid.width(), grid.height());
                                if let Some((changed, requests)) = services.plugins.handle_mouse(
                                    mouse,
                                    editor,
                                    modal.registry(),
                                    term,
                                ) {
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
                            app::services::apply_resize(
                                editor, grid, frontend, services, cols, rows,
                            );
                            needs_redraw = true;
                        }
                        InputEvent::FocusGained | InputEvent::FocusLost => services.focus_changed(),
                    },
                }
            }

            if let Some(code) =
                app::overwrite::run_answer(editor, modal, config, grid, frontend, services)?
            {
                return Ok(code);
            }
            needs_redraw |= process_watcher_events(editor, modal, config, frontend, services);
        } else {
            if !services.programs.is_running()
                && modal.pending_timeout().is_some_and(|d| d.is_zero())
            {
                let actions = modal.on_timeout();
                if let Some(exit_code) =
                    execute_actions(actions, editor, modal, config, grid, frontend, services)?
                {
                    return Ok(exit_code);
                }
                needs_redraw = true;
            }
            needs_redraw |= process_watcher_events(editor, modal, config, frontend, services);
            needs_redraw |= editor.syntax_pending();
            needs_redraw |= editor.expire_yank_flash(Instant::now());
            if hold_armed && services.questions.is_idle(updatetime) {
                cursor_hold_fired = true;
                services.plugin_events.push(PluginEvent::CursorHold);
            }
        }
        needs_redraw |= app::side_panel::follow_tab(editor, services);
        app::theme_choice::follow(config, services);
        needs_redraw |= app::auto_save::tick(editor, modal, config, services);
        needs_redraw |= app::auto_close::tick(editor, modal, config, grid, services);
        note_key_hints(last_mode, modal, services);
        note_mode_change(&mut last_mode, modal, services);
        needs_redraw |= flush_plugin_events(editor, modal, config, grid, services);
        needs_redraw |= debugger::tick(editor, modal, config, grid, services);
        needs_redraw |= app::recovery::tick(editor, modal, config, services);
        if let Some(code) = app::pending_save::tick_with_lsp(
            editor,
            modal,
            config,
            grid,
            Some(&mut *frontend),
            services,
            &mut needs_redraw,
        )? {
            return Ok(code);
        }

        if let Some(text) = services.copier.take_for_terminal() {
            frontend.copy(&text)?;
        }
        if needs_redraw {
            render_frame_with_tree(
                editor,
                modal,
                services.theme.current(),
                grid,
                frontend,
                Some(&*services),
            )?;
        }

        // An accepted name waits for its import: the keys come after it.
        let lsp = services.lsp.as_ref();
        let accepting = lsp.is_some_and(lsp::sync::LspSync::is_accepting);
        if !tty_permit_held && !accepting {
            permits.grant();
            tty_permit_held = true;
        }
    }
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
        let text_rows = win.text_rows(wr.rect.height);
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
        diff_fillers.as_deref(),
    )
}

#[cfg(test)]
mod tests;
