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
use crate::lsp::format::{FORMAT_TIMEOUT_MESSAGE, PendingFormat, formats_on_save};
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
    match action {
        Action::Write(_) | Action::WriteQuit => true,
        Action::RunEx(command) => command.writes_active_file(),
        Action::SubmitCommand => modal
            .cmdline_snapshot()
            .filter(|line| line.prompt == ':')
            .and_then(|line| ruvi_modal::parse_ex_command(&line.text).ok())
            .is_some_and(|command| command.writes_active_file()),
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

/// Said when the file of a save that waited is gone, so nothing was written.
const CLOSED_MESSAGE: &str = "Not written: the file was closed before it was formatted";

/// What the event loop does after one action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Run the next action.
    Next,
    /// Drop the actions that came after this one.
    Stop,
    /// Leave Ruvi with this exit code.
    Exit(i32),
}

/// Whether a write waits for formatting.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "an action to run now is lost unless it is run"]
pub(crate) enum Deferral {
    /// It is parked in `services.pending_save`, which runs it later.
    Parked,
    /// Nothing holds this action: the caller has to run it.
    RunNow(Action),
}

/// Runs one action of the user: writes a parked save it conflicts with first,
/// and parks the action itself when it is a write that waits for formatting.
/// When the parked save fails the action does not run, so a `:q!` typed before
/// the error was on screen can't lose the text.
pub(crate) fn run_action(
    action: Action,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    mut frontend: Option<&mut TerminalFrontend>,
    services: &mut RuntimeServices,
) -> Result<Step, UiError> {
    // Enter on a command line that covered a failed save only shows the error:
    // the command was typed without seeing it.
    if modal.cmdline_snapshot().is_none() {
        modal.set_message_unread(false);
    } else if action == Action::SubmitCommand && modal.take_unread_message() {
        let _ = modal.execute_action(Action::CancelCommand, editor);
        return Ok(Step::Stop);
    }
    if services.pending_save.is_some() && conflicts(&action) {
        let front = frontend.as_deref_mut();
        let step = flush(editor, modal, config, grid, front, services)?;
        if step == Step::Stop && action == Action::SubmitCommand {
            // Shows the error, which the command line covers.
            let _ = modal.execute_action(Action::CancelCommand, editor);
        }
        if step != Step::Next {
            return Ok(step);
        }
    }
    let action = match try_defer(action, editor, modal, config, services) {
        Deferral::Parked => return Ok(Step::Next),
        Deferral::RunNow(action) => action,
    };
    let code = execute_single_action(action, editor, modal, config, grid, frontend, services)?;
    Ok(code.map_or(Step::Next, Step::Exit))
}

/// Runs the commands of a line that wait after a `|`, each once what the one
/// before it asked for is done. `None` when there are none to run now.
pub(crate) fn run_queued(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    mut frontend: Option<&mut TerminalFrontend>,
    services: &mut RuntimeServices,
) -> Result<Option<Step>, UiError> {
    let mut done = None;
    while services.pending_save.is_none()
        && !services.programs.is_running()
        && !services.dialog.is_open()
        && let Some(action) = modal.take_queued_ex()
    {
        let front = frontend.as_deref_mut();
        let step = run_action(action, editor, modal, config, grid, front, services)?;
        done = Some(step);
        if step != Step::Next {
            break;
        }
    }
    Ok(done)
}

/// Starts async format-on-save and parks the write action in
/// `services.pending_save` when `action` writes the active buffer and a
/// language server formats it. Anything else is handed back to run now.
pub(crate) fn try_defer(
    action: Action,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> Deferral {
    if !writes_active_buffer(&action, modal) {
        return Deferral::RunNow(action);
    }
    let Some(pending) = start_format(editor, config, services) else {
        return Deferral::RunNow(action);
    };

    let deferred_action = match action {
        Action::SubmitCommand => {
            let Some(cmd) = modal.take_submitted_ex_command(editor) else {
                if let Some(lsp) = services.lsp.as_mut() {
                    lsp.cancel_refactor(pending.id);
                }
                return Deferral::RunNow(Action::SubmitCommand);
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
    Deferral::Parked
}

/// Asks a language server to format the active buffer. `None` when none will:
/// the file has no name, its type is not formatted, or no server has it.
fn start_format(
    editor: &EditorState,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> Option<PendingFormat> {
    let buf = editor.active_buffer();
    let path = buf.path()?;
    let filetype = buf
        .filetype()
        .map(str::to_owned)
        .or_else(|| ruvi_core::statusline::guess_filetype(path));
    if !formats_on_save(&config.format, filetype.as_deref()) {
        return None;
    }
    let lsp = services.lsp.as_mut()?;
    lsp.start_format_before_write(editor, &config.format)
}

/// Flushes any pending save immediately before a conflicting action runs.
/// [`Step::Stop`] says it was not written, or that it opened a question.
pub(crate) fn flush(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: Option<&mut TerminalFrontend>,
    services: &mut RuntimeServices,
) -> Result<Step, UiError> {
    let Some(pending) = services.pending_save.take() else {
        return Ok(Step::Next);
    };
    if let Some(lsp) = services.lsp.as_mut() {
        lsp.cancel_refactor(pending.refactor_id);
        if let Some(message) = lsp.take_message() {
            modal.set_status_message(Some(message));
        }
    }
    complete(pending, editor, modal, config, grid, frontend, services)
}

/// Writes a save that still waits when the event loop ends without a quit, as
/// when the terminal is gone.
pub(crate) fn finish(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    services: &mut RuntimeServices,
) {
    if let Err(err) = flush(editor, modal, config, grid, None, services) {
        log::error!("the waiting save failed: {err}");
    }
}

/// Checks whether an in-flight format-on-save has finished or timed out, and
/// completes the deferred write when ready. Sets `*needs_redraw = true` when
/// the deferred write executes.
pub(crate) fn tick(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: Option<&mut TerminalFrontend>,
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
    let step = complete(pending, editor, modal, config, grid, frontend, services)?;
    if let Step::Exit(code) = step {
        return Ok(Some(code));
    }
    if step == Step::Stop && modal.cmdline_snapshot().is_some() {
        modal.set_message_unread(true);
    }
    flush_plugin_events(editor, modal, config, grid, services);
    Ok(None)
}

/// Runs [`crate::app::services::lsp_tick`], completes any ready or timed-out
/// deferred save, and runs [`crate::app::services::externals_tick`].
pub(crate) fn tick_with_lsp(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    mut frontend: Option<&mut TerminalFrontend>,
    services: &mut RuntimeServices,
    needs_redraw: &mut bool,
) -> Result<Option<i32>, UiError> {
    *needs_redraw |= crate::app::services::lsp_tick(editor, modal, config, services);
    if let Some(code) = tick(
        editor,
        modal,
        config,
        grid,
        frontend.as_deref_mut(),
        services,
        needs_redraw,
    )? {
        return Ok(Some(code));
    }
    let queued = run_queued(editor, modal, config, grid, frontend, services)?;
    *needs_redraw |= queued.is_some();
    if let Some(Step::Exit(code)) = queued {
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
    frontend: Option<&mut TerminalFrontend>,
    services: &mut RuntimeServices,
) -> Result<Step, UiError> {
    if editor.buffer(pending.buffer_id).is_none() {
        modal.set_status_message(Some(CLOSED_MESSAGE.to_owned()));
        return Ok(Step::Stop);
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
    log::debug!(
        target: "ruvi::lsp",
        "completing deferred format-on-save write of {:?}, started at {:?}, now {:?}",
        pending.buffer_id,
        pending.version,
        editor.active_buffer().version()
    );
    let buffer = pending.buffer_id;
    if let Some(code) =
        execute_single_action(action, editor, modal, config, grid, frontend, services)?
    {
        return Ok(Step::Exit(code));
    }
    // An answer runs the command again on the active file, so focus stays.
    let asked = modal.overwrite_question().is_some() || modal.save_question().is_some();
    if asked && services.dialog.is_open() {
        return Ok(Step::Stop);
    }
    // `:w other` leaves the buffer modified, so its message is what tells.
    let saved = editor.buffer(buffer).is_none_or(|buf| !buf.is_dirty())
        || modal
            .status_message()
            .is_some_and(|message| message.ends_with("written"));
    if editor.focus_window(previous_window) {
        editor.go_to_buffer(previous_buffer);
    }
    Ok(if saved { Step::Next } else { Step::Stop })
}

/// The same write, leaving every window open. The commands after its `|` were
/// for that window too, so they don't run.
fn without_quit(action: Action) -> Action {
    match action {
        Action::RunEx(ExCommand::Sequence { first, .. }) => without_quit(Action::RunEx(*first)),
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
#[path = "pending_save_disk_tests.rs"]
mod disk_tests;

#[cfg(test)]
#[path = "pending_save_window_tests.rs"]
mod window_tests;
