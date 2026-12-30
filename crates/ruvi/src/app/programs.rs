//! Runs the programs of `:!`, `:%!` and `:r !` (decision 0105) as the user,
//! outside any sandbox, like a terminal would. Only the engine decides which
//! line may run one ([`ruvi_modal::ex_run::PendingProgram`]).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(test)]
use ruvi_modal::InterruptSource;
use ruvi_modal::ex_run::{PROGRAM_OUTPUT_COMMAND, PendingProgram, ProgramOutput};

use super::read_only_view::{PROGRAM_FILETYPE, open_view};
use crate::*;

#[cfg(unix)]
mod running;

/// Runs commands when `$SHELL` names none.
const DEFAULT_SHELL: &str = "/bin/sh";
/// The most that a program may print.
const MAX_PRINTED_BYTES: usize = 64 * 1024 * 1024;
/// What the view of a program's output is called.
const VIEW_NAME: &str = "Program output";

/// The user's shell.
pub(crate) struct Shell {
    path: PathBuf,
    #[cfg(test)]
    interrupt: Arc<dyn InterruptSource>,
    max_printed: usize,
}

#[cfg(test)]
struct NeverInterrupt;

#[cfg(test)]
impl InterruptSource for NeverInterrupt {
    fn reset(&self) {}

    fn interrupted(&self) -> bool {
        false
    }
}

impl Shell {
    /// `$SHELL` (or `/bin/sh` when unset or relative).
    pub(crate) fn new() -> Self {
        Self {
            path: shell_path(std::env::var_os("SHELL")),
            #[cfg(test)]
            interrupt: Arc::new(NeverInterrupt),
            max_printed: MAX_PRINTED_BYTES,
        }
    }
}

/// The shell that `named` gives. A relative one could come from the project.
fn shell_path(named: Option<OsString>) -> PathBuf {
    named
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| Path::new(DEFAULT_SHELL).to_path_buf())
}

#[cfg(not(unix))]
impl Shell {
    pub(super) fn spawn(
        &self,
        _: String,
        _: Option<String>,
        _: Arc<AtomicBool>,
        done: impl FnOnce(Result<ProgramOutput, String>) + Send + 'static,
    ) -> std::io::Result<()> {
        let _ = (&self.path, self.max_printed);
        done(Err("Programs can't be run on this system yet".to_owned()));
        Ok(())
    }
}

/// One foreground `:!`, `:[range]!`, or `:r !` command running on a worker thread.
struct PendingProgramRun {
    id: u64,
    pending: PendingProgram,
    cancel: Arc<AtomicBool>,
    stopping: bool,
}

/// Foreground shell command state owned by [`RuntimeServices`].
pub(crate) struct ProgramState {
    shell: Shell,
    pending: Option<PendingProgramRun>,
    next_id: u64,
}

impl Default for ProgramState {
    fn default() -> Self {
        Self {
            shell: Shell::new(),
            pending: None,
            next_id: 1,
        }
    }
}

impl ProgramState {
    /// Whether a foreground shell command is currently running.
    #[must_use]
    pub(crate) const fn is_running(&self) -> bool {
        self.pending.is_some()
    }

    /// Signals `<C-c>` cancellation to the running shell process group.
    /// Returns `true` when the status line should redraw.
    pub(crate) fn cancel(&mut self) -> bool {
        let Some(run) = self.pending.as_mut() else {
            return false;
        };
        run.cancel.store(true, Ordering::SeqCst);
        let changed = !run.stopping;
        run.stopping = true;
        changed
    }

    /// Live command-line status text while a program runs, fitted to `cols`.
    #[must_use]
    pub(crate) fn status_line(&self, cols: u16) -> Option<String> {
        let run = self.pending.as_ref()?;
        let max_cols = usize::from(cols);
        let command = single_line(run.pending.command());
        let (prefix, suffix) = if run.stopping {
            ("Stopping !", "...")
        } else {
            ("Running !", " (Ctrl-C to stop)")
        };
        Some(fit_status(prefix, &command, suffix, max_cols))
    }
}

/// Starts the validated program parked in `modal` on a background worker thread.
pub(super) fn start(modal: &mut ModalEngine, services: &mut RuntimeServices) {
    let Some(mut pending) = modal.take_pending_program() else {
        return;
    };
    if services.programs.is_running() {
        modal.show_error("A program is already running".to_owned());
        return;
    }
    let id = services.programs.next_id;
    services.programs.next_id = id.wrapping_add(1);
    let command = pending.command().to_owned();
    let input = pending.take_input();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let tx = services.event_tx.clone();
    services.programs.pending = Some(PendingProgramRun {
        id,
        pending,
        cancel,
        stopping: false,
    });
    if let Err(err) = services
        .programs
        .shell
        .spawn(command, input, worker_cancel, move |result| {
            let _ = tx.send(AppEvent::ProgramFinished { id, result });
        })
    {
        services.programs.pending = None;
        modal.show_error(format!("Cannot start program: {err}"));
    }
}

/// Foreground input guard active while a shell command runs: routes `<C-c>` to
/// cancel the process group, keeps resizes and focus events working, and drops
/// other keys, pastes, and mouse events so nothing replays on completion.
pub(crate) fn handle_input(
    input: &InputEvent,
    editor: &mut EditorState,
    grid: &mut CellGrid,
    frontend: &mut TerminalFrontend,
    services: &mut RuntimeServices,
) -> bool {
    match *input {
        InputEvent::Key(key_ev) => {
            if let Some(kp) = map_ui_key_event(key_ev)
                && kp.code == ModalKeyCode::Char('c')
                && kp.modifiers == ModalKeyModifiers::CTRL
            {
                return services.programs.cancel();
            }
            false
        }
        InputEvent::Resize { cols, rows } => {
            app::services::apply_resize(editor, grid, frontend, services, cols, rows);
            true
        }
        InputEvent::FocusGained | InputEvent::FocusLost => {
            services.focus_changed();
            false
        }
        InputEvent::Paste(_) | InputEvent::Mouse(_) => false,
    }
}

/// Completes a finished foreground shell command, invalidates the terminal grid,
/// and either opens `Program output` or commits the single undo step.
#[expect(clippy::too_many_arguments, reason = "borrows runtime subsystems")]
pub(crate) fn finish(
    id: u64,
    result: Result<ProgramOutput, String>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    grid: &mut CellGrid,
    frontend: &mut TerminalFrontend,
    services: &mut RuntimeServices,
) -> bool {
    if services
        .programs
        .pending
        .as_ref()
        .is_none_or(|run| run.id != id)
    {
        return false;
    }
    let Some(run) = services.programs.pending.take() else {
        return false;
    };
    frontend.invalidate_all();
    match modal.finish_program(run.pending, result, editor) {
        Ok(outcome) => {
            sync_buffer_services(editor, modal, services, config);
            if matches!(
                outcome,
                DispatchOutcome::Custom(ref cmd_id) if cmd_id.as_str() == PROGRAM_OUTPUT_COMMAND
            ) {
                show_output(editor, modal, grid);
                sync_buffer_services(editor, modal, services, config);
            } else if viewports_need_sync(editor, grid.width(), grid.height()) {
                sync_viewport(editor, grid.width(), grid.height());
            }
        }
        Err(err) => {
            log::debug!("program returned modal error: {err}");
        }
    }
    true
}

/// Cancels any foreground shell command still running when the event loop exits.
pub(crate) fn cancel_pending(services: &mut RuntimeServices) {
    let _ = services.programs.cancel();
}

/// Opens what the last `:!` printed in a read-only view.
pub(super) fn show_output(editor: &mut EditorState, modal: &mut ModalEngine, grid: &CellGrid) {
    if let Some(text) = modal.take_program_output() {
        open_view(VIEW_NAME, &text, PROGRAM_FILETYPE, editor, grid);
    }
}

fn single_line(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

fn fit_status(prefix: &str, command: &str, suffix: &str, max_cols: usize) -> String {
    let full = format!("{prefix}{command}{suffix}");
    if max_cols == 0 || full.chars().count() <= max_cols {
        return full;
    }
    let overhead = prefix.chars().count() + suffix.chars().count();
    if max_cols > overhead + 1 {
        let keep = max_cols - overhead - 1;
        let truncated: String = command.chars().take(keep).collect();
        return format!("{prefix}{truncated}…{suffix}");
    }
    full.chars().take(max_cols).collect()
}
