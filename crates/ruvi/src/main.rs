#![forbid(unsafe_code)]
//! Ruvi terminal text editor binary entrypoint.
//!
//! Wires together [`ruvi_core`], [`ruvi_modal`], [`ruvi_tui`], and
//! [`ruvi_protocols`] behind a synchronous first-frame-first boot path with
//! `AppEvent` burst coalescing, `<C-z>`/`SIGCONT` terminal re-arming, and
//! deferred OS clipboard initialization.

pub mod cli;
pub mod clipboard;
pub mod config;
pub mod theme;

use std::io::{IsTerminal, Read};
use std::time::Duration;

use ruvi_core::coords::{CharIdx, DisplayCol, VisualRow};
use ruvi_core::editor::{EditorState, MemoryClipboard};
use ruvi_modal::{
    Action, DispatchOutcome, KeyCode as ModalKeyCode, KeyModifiers as ModalKeyModifiers, KeyPress,
    ModalEngine, Mode, ScopeContext,
};
use ruvi_tui::tui::{CrosstermFrontend, send_sigtstp};
use ruvi_tui::ui::{
    CellGrid, Frontend, InputEvent, KeyCode as UiKeyCode, KeyEvent as UiKeyEvent, KeyEventKind,
    KeyModifiers as UiKeyModifiers, MouseButton, MouseEvent, MouseKind, UiError, UiTheme,
    gutter_width, render_snapshot_to_grid, viewport_text_size,
};

use crate::cli::ParsedCli;
use crate::clipboard::OsClipboard;
use crate::config::{RuviConfig, TrustedRoots, XdgPaths, init_tracing};
use crate::theme::{builtin_catppuccin_mocha, load_theme_or_default};

const IDLE_POLL_TIMEOUT: Duration = Duration::from_secs(3600);
const MAX_BURST_EVENTS: usize = 256;
const MOUSE_SCROLL_LINES: usize = 3;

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
}

fn main() {
    // Parse CLI flags (--help / --version) BEFORE checking stdout TTY so
    // `ruvi --help | cat` and `ruvi --version | cat` succeed cleanly.
    let parsed_cli = cli::parse_cli();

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

fn run(parsed_cli: ParsedCli, stdin_bytes: Option<Vec<u8>>) -> Result<i32, UiError> {
    let (config, ui_theme, _trusted_roots) = match XdgPaths::resolve() {
        Ok(paths) => {
            let _ = init_tracing(&paths);
            let cfg = RuviConfig::load(&paths);
            let theme =
                load_theme_or_default(&cfg.theme, &paths.themes_dir(), cfg.transparent_background);
            let trust = TrustedRoots::load_or_default(&paths);
            (cfg, theme, trust)
        }
        Err(_) => {
            let cfg = RuviConfig::default();
            let theme = builtin_catppuccin_mocha(cfg.transparent_background);
            (cfg, theme, TrustedRoots::default())
        }
    };

    // Start with zero-cost MemoryClipboard; swap in lazy OsClipboard only after Frame 1.
    let mut editor =
        EditorState::with_options(config.to_window_options(), Box::new(MemoryClipboard::new()));
    let mut modal = ModalEngine::new();
    modal.set_timeoutlen(config.timeoutlen_duration());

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

    if let Some(err_msg) = startup_error {
        modal.set_status_message(Some(err_msg));
    }

    let mut frontend = CrosstermFrontend::new()?;
    let (term_cols, term_rows) = frontend.size()?;
    let mut grid = CellGrid::new(term_cols, term_rows);

    // Render Frame 1 immediately before touching arboard or deferred resources.
    render_frame(&mut editor, &modal, &ui_theme, &mut grid, &mut frontend)?;

    // Install lazy long-lived OS clipboard after Frame 1.
    if config.clipboard == "unnamedplus" {
        editor.set_clipboard(Box::new(OsClipboard::new()));
    }

    let exit_code = event_loop(
        &mut editor,
        &mut modal,
        &ui_theme,
        &config,
        &mut grid,
        &mut frontend,
    )?;

    drop(frontend);
    Ok(exit_code)
}

fn event_loop(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    theme: &UiTheme,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut CrosstermFrontend,
) -> Result<i32, UiError> {
    let mut raw_burst: Vec<AppEvent> = Vec::with_capacity(32);
    let mut coalesced: Vec<AppEvent> = Vec::with_capacity(32);

    loop {
        raw_burst.clear();
        coalesced.clear();

        let pending_wait = modal.pending_timeout();
        let wait_timeout = pending_wait.unwrap_or(IDLE_POLL_TIMEOUT);

        match frontend.poll_event(wait_timeout)? {
            Some(ev) => {
                raw_burst.push(input_to_app_event(ev));
                while raw_burst.len() < MAX_BURST_EVENTS {
                    match frontend.poll_event(Duration::ZERO)? {
                        Some(next) => raw_burst.push(input_to_app_event(next)),
                        None => break,
                    }
                }
            }
            None => {
                if pending_wait.is_some() {
                    let actions = modal.on_timeout();
                    if let Some(exit_code) =
                        execute_actions(actions, editor, modal, theme, grid, frontend)?
                    {
                        return Ok(exit_code);
                    }
                    render_frame(editor, modal, theme, grid, frontend)?;
                }
                continue;
            }
        }

        coalesce_events(&raw_burst, &mut coalesced);
        let mut needs_redraw = false;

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
                AppEvent::Input(input) => match input {
                    InputEvent::Key(key_ev) => {
                        if let Some(kp) = map_ui_key_event(key_ev) {
                            let ctx = build_scope_context(editor);
                            let actions = modal.handle_key(kp, &ctx);
                            if let Some(exit_code) =
                                execute_actions(actions, editor, modal, theme, grid, frontend)?
                            {
                                return Ok(exit_code);
                            }
                            needs_redraw = true;
                        }
                    }
                    InputEvent::Paste(text) => {
                        let actions = modal.handle_paste(text);
                        if let Some(exit_code) =
                            execute_actions(actions, editor, modal, theme, grid, frontend)?
                        {
                            return Ok(exit_code);
                        }
                        needs_redraw = true;
                    }
                    InputEvent::Mouse(mouse) => {
                        if config.mouse && handle_mouse_event(mouse, editor, modal, grid) {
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

        if needs_redraw {
            render_frame(editor, modal, theme, grid, frontend)?;
        }
    }
}

fn execute_actions(
    actions: Vec<Action>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    theme: &UiTheme,
    grid: &mut CellGrid,
    frontend: &mut CrosstermFrontend,
) -> Result<Option<i32>, UiError> {
    for action in actions {
        match modal.execute_action(action, editor) {
            Ok(outcome) => match outcome {
                DispatchOutcome::Quit => return Ok(Some(0)),
                DispatchOutcome::CQuit => return Ok(Some(1)),
                DispatchOutcome::Suspend => {
                    frontend.suspend_prepare()?;
                    let _ = send_sigtstp();
                    let rearm_res = frontend.resume_rearm();
                    frontend.invalidate_all();
                    rearm_res?;
                    if let Ok((cols, rows)) = frontend.size() {
                        grid.resize(cols, rows);
                        sync_viewport(editor, cols, rows);
                    }
                    render_frame(editor, modal, theme, grid, frontend)?;
                }
                DispatchOutcome::Continue
                | DispatchOutcome::ToggleWrap(_)
                | DispatchOutcome::FocusWindow(_)
                | DispatchOutcome::Custom(_) => {}
            },
            Err(err) => {
                // ModalEngine records the error message on its status_message field.
                tracing::debug!(error = %err, "action returned modal error");
            }
        }
    }
    Ok(None)
}

fn build_scope_context(editor: &EditorState) -> ScopeContext {
    let mut ctx = ScopeContext::new(editor.active_buffer_id());
    if let Some(ft) = editor.active_buffer().filetype() {
        ctx = ctx.with_filetype(ft);
    }
    ctx
}

fn sync_viewport(editor: &mut EditorState, term_cols: u16, term_rows: u16) {
    let line_count = editor.active_buffer().len_lines().max(1);
    let (text_cols, text_rows) = viewport_text_size(
        term_cols,
        term_rows,
        line_count,
        &editor.active_window().options,
    );
    if editor.active_window().viewport() != (text_cols, text_rows) {
        editor.set_viewport(text_cols, text_rows);
    }
}

fn render_frame<F: Frontend>(
    editor: &mut EditorState,
    modal: &ModalEngine,
    theme: &UiTheme,
    grid: &mut CellGrid,
    frontend: &mut F,
) -> Result<(), UiError> {
    let (term_cols, term_rows) = frontend.size().unwrap_or((grid.width(), grid.height()));
    if term_cols != grid.width() || term_rows != grid.height() {
        grid.resize(term_cols, term_rows);
    }
    sync_viewport(editor, term_cols, term_rows);
    let snapshot = editor.render_snapshot(
        modal.mode().label(),
        modal.cmdline_snapshot(),
        modal.status_message(),
    );
    render_snapshot_to_grid(&snapshot, grid, theme);
    frontend.render(grid)
}

fn handle_mouse_event(
    mouse: MouseEvent,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    grid: &CellGrid,
) -> bool {
    match mouse.kind {
        MouseKind::ScrollDown => {
            let _ = modal.execute_action(Action::MoveDown(MOUSE_SCROLL_LINES), editor);
            true
        }
        MouseKind::ScrollUp => {
            let _ = modal.execute_action(Action::MoveUp(MOUSE_SCROLL_LINES), editor);
            true
        }
        MouseKind::Down(MouseButton::Left) => {
            if let Some(target_char) = mouse_click_to_char_idx(
                mouse.column,
                mouse.row,
                grid.width(),
                grid.height(),
                editor,
                modal.mode(),
            ) {
                editor.set_cursor(target_char);
                true
            } else {
                false
            }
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
            AppEvent::Tick => {
                if !matches!(out.last(), Some(AppEvent::Tick)) {
                    out.push(AppEvent::Tick);
                }
            }
            AppEvent::Input(_) => out.push(ev.clone()),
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

/// Maps a 0-based terminal mouse `(col, row)` click to a buffer [`CharIdx`]
/// through [`ruvi_core::display_map::DisplayMap::visual_to_buffer`], respecting gutter width,
/// horizontal `left_col`, `breakindent`, tabs, wide graphemes, and Normal/Insert
/// end-of-line clamping.
#[must_use]
pub fn mouse_click_to_char_idx(
    mouse_col: u16,
    mouse_row: u16,
    term_cols: u16,
    term_rows: u16,
    editor: &EditorState,
    mode: Mode,
) -> Option<CharIdx> {
    let line_count = editor.active_buffer().len_lines().max(1);
    let win = editor.active_window();
    let (_, text_rows) = viewport_text_size(term_cols, term_rows, line_count, &win.options);
    if mouse_row >= text_rows {
        return None;
    }

    let gutter = gutter_width(line_count, &win.options).min(term_cols.saturating_sub(1));
    let vrow_idx = win.top_visual_row.0 + usize::from(mouse_row);
    win.display_map().visual_row(VisualRow(vrow_idx))?;

    let left_col = if win.options.wrap { 0 } else { win.left_col.0 };
    let vcol = left_col + usize::from(mouse_col.saturating_sub(gutter));
    let buf = editor.active_buffer();
    let rope = buf.rope();
    let bp = win
        .display_map()
        .visual_to_buffer(VisualRow(vrow_idx), DisplayCol(vcol), rope);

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

#[cfg(test)]
mod tests {
    use super::*;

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
        let enter_insert = map_ui_key_event(UiKeyEvent::new(
            UiKeyCode::Char('i'),
            UiKeyModifiers::NONE,
        ))
        .unwrap();
        for act in modal.handle_key(enter_insert, &ctx) {
            modal.execute_action(act, &mut editor).unwrap();
        }
        assert_eq!(modal.mode(), Mode::Insert);

        let inputs = [
            // Kitty REPORT_ALTERNATE_KEYS (shifted glyph resolved, SHIFT cleared)
            (UiKeyEvent::new(UiKeyCode::Char('A'), UiKeyModifiers::NONE), 'A'),
            (UiKeyEvent::new(UiKeyCode::Char(':'), UiKeyModifiers::NONE), ':'),
            (UiKeyEvent::new(UiKeyCode::Char('"'), UiKeyModifiers::NONE), '"'),
            (UiKeyEvent::new(UiKeyCode::Char('É'), UiKeyModifiers::NONE), 'É'),
            // Legacy terminal uppercase / shifted symbol with SHIFT flag intact
            (UiKeyEvent::new(UiKeyCode::Char('Z'), UiKeyModifiers::SHIFT), 'Z'),
            (UiKeyEvent::new(UiKeyCode::Char('?'), UiKeyModifiers::SHIFT), '?'),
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
}
