//! Deferred active-buffer writes waiting for asynchronous LSP format-on-save.
//!
//! When a write command (`:w`, `:wq`, `:x`, `ZZ`, ...) triggers format-on-save
//! on a buffer with an attached language server, the write is parked in
//! [`PendingSave`] instead of blocking the main event loop. The write completes
//! as soon as `SyncNotice::Refactor` arrives, when `FormatConfig::timeout_ms`
//! expires, or immediately before a conflicting action (buffer switch, quit,
//! or another save).

use std::time::{Duration, Instant};

use ruvi_core::editor::{BufferId, WindowId};
use ruvi_core::tx::BufferVersion;
use ruvi_modal::{Action, ExCommand};

use crate::app::actions::{execute_single_action, flush_plugin_events};
use crate::lsp::format::{FORMAT_TIMEOUT_MESSAGE, formats_on_save};
use crate::*;

/// An active-buffer write parked while LSP formatting runs in the background.
pub(crate) struct PendingSave {
    /// The [`lsp::sync::LspSync`] refactor request identifier.
    pub(crate) refactor_id: u64,
    /// The buffer that was active when the write was requested.
    pub(crate) buffer_id: BufferId,
    /// The window the write was requested in, the only one it may close.
    pub(crate) window: WindowId,
    /// The buffer version when formatting started.
    pub(crate) version: BufferVersion,
    /// When the editor stops waiting and writes the buffer as it is.
    pub(crate) deadline: Instant,
    /// The write action to execute once formatting finishes or times out.
    pub(crate) action: Action,
}

/// Time until the pending format-on-save deadline, for the event loop's
/// `recv_timeout` wait calculation.
#[must_use]
pub(crate) fn wait(services: &RuntimeServices, now: Instant) -> Option<Duration> {
    services
        .pending_save
        .as_ref()
        .map(|pending| pending.deadline.saturating_duration_since(now))
}

/// Whether `action` writes the active buffer (`:w`, `:wq`, `:x`, `ZZ`).
#[must_use]
pub(crate) fn writes_active_buffer(action: &Action, modal: &ModalEngine) -> bool {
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

/// Whether `action` conflicts with an in-flight deferred save (switching
/// buffers/windows/tabs, triggering another save or Ex command, quitting, or
/// running a custom command) and must flush it first.
#[must_use]
pub(crate) const fn conflicts(action: &Action) -> bool {
    matches!(
        action,
        Action::Write(_)
            | Action::WriteQuit
            | Action::Quit
            | Action::ForceQuit
            | Action::CQuit
            | Action::SubmitCommand
            | Action::RunEx(_)
            | Action::ConfirmKey(_)
            | Action::CloseWindow
            | Action::OnlyWindow
            | Action::CycleWindow { .. }
            | Action::FocusWindow(_)
            | Action::SwitchRecentWindow
            | Action::NextTab(_)
            | Action::PrevTab(_)
            | Action::SplitWindow { .. }
            | Action::JumpBack(_)
            | Action::JumpForward(_)
            | Action::QuickfixSelectCurrent
            | Action::Custom(_)
    )
}

/// Starts async format-on-save and parks the write action in
/// `services.pending_save` when `action` writes the active buffer and a
/// language server formats it. Returns `None` if deferred, or `Some(action)`
/// to execute immediately.
pub(crate) fn try_defer(
    action: Action,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> Option<Action> {
    if !writes_active_buffer(&action, modal) {
        return Some(action);
    }
    let filetype = {
        let buf = editor.active_buffer();
        let path = buf.path()?;
        buf.filetype()
            .map(str::to_owned)
            .or_else(|| ruvi_core::statusline::guess_filetype(path))
    };
    if !formats_on_save(&config.format, filetype.as_deref()) {
        return Some(action);
    }
    let pending = services
        .lsp
        .as_mut()?
        .start_format_before_write(editor, &config.format)?;

    let deferred_action = match action {
        Action::SubmitCommand => {
            let Some(cmd) = modal.take_submitted_ex_command(editor) else {
                if let Some(lsp) = services.lsp.as_mut() {
                    lsp.cancel_refactor(pending.id);
                }
                return Some(Action::SubmitCommand);
            };
            Action::RunEx(cmd)
        }
        other => other,
    };

    services.pending_save = Some(PendingSave {
        refactor_id: pending.id,
        buffer_id: editor.active_buffer_id(),
        window: editor.active_window().id,
        version: editor.active_buffer().version(),
        deadline: pending.deadline,
        action: deferred_action,
    });
    None
}

/// Flushes any pending save immediately before a conflicting action runs.
pub(crate) fn flush(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: Option<&mut CrosstermFrontend>,
    services: &mut RuntimeServices,
) -> Result<Option<i32>, UiError> {
    let Some(pending) = services.pending_save.take() else {
        return Ok(None);
    };
    if let Some(lsp) = services.lsp.as_mut() {
        lsp.cancel_refactor(pending.refactor_id);
        if let Some(message) = lsp.take_message() {
            modal.set_status_message(Some(message));
        }
    }
    complete(pending, editor, modal, config, grid, frontend, services)
}

/// Checks whether an in-flight format-on-save has finished or timed out, and
/// completes the deferred write when ready. Sets `*needs_redraw = true` when
/// the deferred write executes.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: Option<&mut CrosstermFrontend>,
    services: &mut RuntimeServices,
    needs_redraw: &mut bool,
) -> Result<Option<i32>, UiError> {
    let Some(pending) = services.pending_save.as_ref() else {
        return Ok(None);
    };
    let still_pending = services
        .lsp
        .as_ref()
        .is_some_and(|lsp| lsp.is_refactor_pending(pending.refactor_id));
    let timed_out = still_pending && Instant::now() >= pending.deadline;
    if still_pending && !timed_out {
        return Ok(None);
    }

    let pending = services
        .pending_save
        .take()
        .expect("checked pending_save is Some");
    if timed_out {
        if let Some(lsp) = services.lsp.as_mut() {
            lsp.cancel_refactor(pending.refactor_id);
        }
        modal.set_status_message(Some(FORMAT_TIMEOUT_MESSAGE.to_owned()));
    } else if let Some(message) = services
        .lsp
        .as_mut()
        .and_then(lsp::sync::LspSync::take_message)
    {
        modal.set_status_message(Some(message));
    }

    *needs_redraw = true;
    let exit_code = complete(pending, editor, modal, config, grid, frontend, services)?;
    if exit_code.is_none() {
        flush_plugin_events(editor, modal, config, grid, services);
    }
    Ok(exit_code)
}

/// Runs [`crate::app::services::lsp_tick`], completes any ready or timed-out
/// deferred save, and runs [`crate::app::services::externals_tick`].
pub(crate) fn tick_with_lsp(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: Option<&mut CrosstermFrontend>,
    services: &mut RuntimeServices,
    needs_redraw: &mut bool,
) -> Result<Option<i32>, UiError> {
    *needs_redraw |= crate::app::services::lsp_tick(editor, modal, config, services);
    if let Some(code) = tick(
        editor,
        modal,
        config,
        grid,
        frontend,
        services,
        needs_redraw,
    )? {
        return Ok(Some(code));
    }
    *needs_redraw |= crate::app::services::externals_tick(editor, modal, services);
    Ok(None)
}

/// Executes the deferred write action against `pending.buffer_id` without
/// re-triggering format-on-save.
fn complete(
    pending: PendingSave,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: Option<&mut CrosstermFrontend>,
    services: &mut RuntimeServices,
) -> Result<Option<i32>, UiError> {
    if editor.buffer(pending.buffer_id).is_none() {
        return Ok(None);
    }
    // Focus can move while the server formats (a mouse click, a tab a plugin
    // opens), so the write runs where it was asked for. Without that window it
    // still writes, but closes nothing.
    let previous_window = editor.active_window().id;
    let previous_buffer = editor.active_buffer_id();
    let at_origin = editor
        .window(pending.window)
        .is_some_and(|window| window.buffer_id == pending.buffer_id);
    let action = if at_origin {
        editor.focus_window(pending.window);
        pending.action
    } else {
        editor.go_to_buffer(pending.buffer_id);
        without_quit(pending.action)
    };
    tracing::debug!(
        target: "ruvi::lsp",
        buffer = ?pending.buffer_id,
        started_version = ?pending.version,
        current_version = ?editor.active_buffer().version(),
        "completing deferred format-on-save write"
    );
    let result = execute_single_action(action, editor, modal, config, grid, frontend, services);
    if matches!(result, Ok(None)) && editor.focus_window(previous_window) {
        editor.go_to_buffer(previous_buffer);
    }
    result
}

/// The same write, leaving every window open.
fn without_quit(action: Action) -> Action {
    match action {
        Action::WriteQuit => Action::Write(None),
        Action::RunEx(ExCommand::WriteQuit | ExCommand::Exit) => {
            Action::RunEx(ExCommand::Write(None))
        }
        Action::RunEx(ExCommand::ForceWriteQuit | ExCommand::ForceExit) => {
            Action::RunEx(ExCommand::ForceWrite(None))
        }
        other => other,
    }
}

#[cfg(test)]
#[path = "pending_save_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pending_save_window_tests.rs"]
mod window_tests;
