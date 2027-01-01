//! Running command lines: several commands with `|`, one undo step for each
//! line, and stopping a long one with `<C-c>`.

mod filter_key;
mod global;
mod lines;
mod marked_rows;
mod named_files;
mod normal;
mod places;
mod programs;
mod read_file;
mod registers;
mod repeat_keys;
mod retab;
mod saving_as;
mod text_states;
mod web_page;

use std::sync::Arc;
use std::time::{Duration, Instant};

use regex::Regex;

use super::*;
use crate::ex::Typed;

pub use self::programs::{
    PROGRAM_OUTPUT_COMMAND, PROGRAM_START_COMMAND, PendingProgram, ProgramEnd, ProgramOutput,
};
pub use self::web_page::OPEN_PAGE_COMMAND;

/// How often a long command looks for a `<C-c>`.
const INTERRUPT_CHECK: Duration = Duration::from_millis(20);

/// Custom command id `:cd [folder]` produces (`"dir.change"` or `"dir.change <folder>"`).
pub const CHANGE_DIR_COMMAND: &str = "dir.change";
/// Custom command id `:pwd` produces.
pub const PRINT_DIR_COMMAND: &str = "dir.print";

/// How the frontend tells a long command that the user wants it to stop. The
/// command runs on the thread that handles keys, so it has to ask.
pub trait InterruptSource: Send + Sync {
    /// Forgets a `<C-c>` typed before the command started.
    fn reset(&self);
    /// Whether the user typed `<C-c>` since [`Self::reset`].
    fn interrupted(&self) -> bool;
}

/// What a `:g` in progress keeps between lines.
#[derive(Default)]
struct GlobalRun {
    /// Substitutions so far: matches and lines.
    substituted: (usize, usize),
    /// The patterns that its `:s` commands look for, compiled once.
    compiled: Vec<Compiled>,
}

struct Compiled {
    pattern: String,
    flags: SubstituteFlags,
    regex: (String, Regex),
}

/// State of the command lines being run.
#[derive(Default)]
pub(crate) struct ExRun {
    interrupt: Option<Arc<dyn InterruptSource>>,
    checked_at: Option<Instant>,
    global: Option<GlobalRun>,
    normal_depth: usize,
    /// Commands left for the host to run ([`ModalEngine::take_queued_ex`]).
    queued: Option<(String, Typed)>,
    /// The last `:s`, with the pattern it looked for.
    last_substitute: Option<SubstituteSpec>,
    programs: programs::Programs,
}

impl ExRun {
    /// An error once the user typed `<C-c>`. Cheap enough for every line.
    fn check_interrupt(&mut self) -> Result<(), ModalError> {
        let Some(source) = &self.interrupt else {
            return Ok(());
        };
        let now = Instant::now();
        let due = self
            .checked_at
            .is_none_or(|at| now.duration_since(at) >= INTERRUPT_CHECK);
        if !due {
            return Ok(());
        }
        self.checked_at = Some(now);
        if source.interrupted() {
            return Err(ModalError::Interrupted);
        }
        Ok(())
    }
}

const fn leaves(outcome: &DispatchOutcome) -> bool {
    matches!(
        outcome,
        DispatchOutcome::Quit | DispatchOutcome::CQuit | DispatchOutcome::Suspend
    )
}

/// Refuses what the host would do after the command: it can't between lines.
fn text_only(outcome: &DispatchOutcome) -> Result<(), ModalError> {
    if *outcome == DispatchOutcome::Continue {
        return Ok(());
    }
    Err(ModalError::InvalidCommandArgs(
        "Only commands that work on the text run on several lines".to_owned(),
    ))
}

impl ModalEngine {
    /// Sets what tells a long command to stop.
    pub fn set_interrupt_source(&mut self, source: Arc<dyn InterruptSource>) {
        self.ex_run.interrupt = Some(source);
    }

    /// The commands after a `|` that wait for the host: it carries out what
    /// the ones before asked for first. `None` while a question is open.
    pub fn take_queued_ex(&mut self) -> Option<Action> {
        if self.asks_something() {
            return None;
        }
        let (rest, typed) = self.ex_run.queued.take()?;
        let command = match self.user_command(&rest) {
            None => ExCommand::parse(&rest).ok().map(|c| c.typed(typed)),
            Some(_) => None,
        };
        Some(Action::RunEx(command.unwrap_or(ExCommand::Sequence {
            first: Box::new(ExCommand::NoOp),
            rest,
            typed,
        })))
    }

    /// Drops the commands that wait, when the one before them was called off.
    pub(crate) fn drop_queued_ex(&mut self) {
        self.ex_run.queued = None;
    }

    fn asks_something(&self) -> bool {
        self.has_pending_confirm() || self.overwrite_question().is_some()
    }

    /// The command a plugin added that `text` runs, and its arguments. It
    /// takes the whole line, `|` included.
    pub(crate) fn user_command(&self, text: &str) -> Option<(CommandId, String)> {
        let body = ex::without_colons(text);
        let (name, args) = body
            .split_once(char::is_whitespace)
            .map_or((body, ""), |(name, args)| (name, args.trim()));
        find_user_command(&self.user_commands, name)
            .map(|(_, command)| (command.id.clone(), args.to_owned()))
    }

    /// Runs a typed command line.
    pub(crate) fn run_ex_line(
        &mut self,
        text: &str,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        self.drop_queued_ex();
        let typed = Typed::new(self.host_follows());
        self.as_one_change(editor, |engine, editor| {
            engine.run_ex_text(text, typed, editor)
        })
    }

    /// Runs `text` inside a command that is already one undo step.
    fn run_ex_text(
        &mut self,
        text: &str,
        typed: Typed,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        if let Some((id, args)) = self.user_command(text) {
            self.custom_args = Some(args);
            return Ok(DispatchOutcome::Custom(id));
        }
        let command = ExCommand::parse(text)?.typed(typed);
        self.execute_ex_command(command, editor)
    }

    /// Makes one undo step of what `run` changes in the active file, and one
    /// write to the system clipboard of what it yanks.
    fn as_one_change<T>(
        &mut self,
        editor: &mut EditorState,
        run: impl FnOnce(&mut Self, &mut EditorState) -> T,
    ) -> T {
        let id = editor.active_buffer_id();
        let opened = editor.buffer_mut(id).is_some_and(Buffer::begin_undo_block);
        let holds = editor.hold_clipboard();
        if opened && let Some(source) = &self.ex_run.interrupt {
            source.reset();
        }
        let result = run(self, editor);
        if holds {
            editor.release_clipboard();
        }
        if opened && let Some(buffer) = editor.buffer_mut(id) {
            buffer.end_undo_block();
        }
        result
    }

    /// Whether the host sees the outcome of each command: not inside `:g`,
    /// `:norm`, a macro or another shortcut.
    pub(crate) const fn host_follows(&self) -> bool {
        self.action_depth <= 1
            && self.ex_run.global.is_none()
            && self.ex_run.normal_depth == 0
            && !self.macro_recorder.is_replaying()
            && !self.feeding_keys
    }

    /// Runs `first | rest`, up to the first error. A command the host has a
    /// part in ends this step: the ones after it wait in the queue.
    pub(crate) fn run_sequence(
        &mut self,
        first: ExCommand,
        rest: String,
        typed: Typed,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        self.as_one_change(editor, |engine, editor| {
            engine.run_steps(first, rest, typed, editor)
        })
    }

    fn run_steps(
        &mut self,
        first: ExCommand,
        rest: String,
        typed: Typed,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let (mut command, mut rest) = (first, rest);
        let mut outcome;
        loop {
            let retried = command.clone();
            outcome = match self.execute_ex_command(command, editor) {
                Ok(outcome) => outcome,
                Err(err) => {
                    // Overwriting a file that changed on disk goes on with the rest.
                    self.retry_with_rest(&retried, &rest, typed);
                    return Err(err);
                }
            };
            if leaves(&outcome) || ex::without_colons(&rest).is_empty() {
                return Ok(outcome);
            }
            let host_acts = outcome != DispatchOutcome::Continue || self.asks_something();
            if host_acts && self.host_follows() {
                self.ex_run.queued = Some((rest, typed));
                return Ok(outcome);
            }
            if self.user_command(&rest).is_some() {
                return self.run_ex_text(&rest, typed, editor);
            }
            let next = ExCommand::parse(&rest)?.typed(typed);
            if next.writes_active_file() && self.host_follows() {
                self.ex_run.queued = Some((rest, typed));
                return Ok(outcome);
            }
            (command, rest) = match next {
                ExCommand::Sequence { first, rest, .. } => (*first, rest),
                only => (only, String::new()),
            };
        }
    }
}

impl ExCommand {
    /// Whether the command, or the first of several, writes the active file,
    /// which the host may want to format before.
    #[must_use]
    pub fn writes_active_file(&self) -> bool {
        match self {
            Self::Write(_)
            | Self::ForceWrite(_)
            | Self::SaveAs { .. }
            | Self::WriteQuit
            | Self::ForceWriteQuit
            | Self::Exit
            | Self::ForceExit => true,
            Self::Sequence { first, .. } => first.writes_active_file(),
            _ => false,
        }
    }
}
