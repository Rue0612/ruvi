//! Running a program from the command line: `:!`, `:[range]!` and `:r !`.

use ruvi_core::editor::BufferId;
use ruvi_core::tx::{BufferVersion, TxError};

use super::lines::{commit, insert_lines, remove_lines, replace_lines, text_of};
use super::*;
use crate::ex::{ProgramCommand, ProgramOp, names_file_with_percent};

/// Said when a `%` reached the program as it is.
const PERCENT_NOTE: &str = "Ruvi doesn't put the file's name in place of %";
/// Longest part of what a failed program said that its message quotes.
const QUOTED_CHARS: usize = 200;

/// Custom command id of a `:!` whose output waits to be shown.
pub const PROGRAM_OUTPUT_COMMAND: &str = "program.output";
/// Custom command id of a validated program waiting for the host to start it.
pub const PROGRAM_START_COMMAND: &str = "program.start";

/// What the engine keeps for programs.
#[derive(Default)]
pub(super) struct Programs {
    runner: Option<Box<dyn ProgramRunner>>,
    /// When `true`, `run_program` parks a [`PendingProgram`] for the host
    /// instead of blocking on `runner`.
    async_host: bool,
    /// Validated program waiting for [`ModalEngine::take_pending_program`].
    pending: Option<PendingProgram>,
    /// The last command, for `:!!`.
    last: Option<String>,
    output: Option<String>,
    /// Whether one ran since the host last asked.
    ran: bool,
}

/// A validated `:!`, `:[range]!`, or `:r !` command ready for the host to run
/// asynchronously. Can only be created by [`ModalEngine`] after `Typed`
/// validation (decision 0105).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingProgram {
    command: String,
    input: Option<String>,
    target: ProgramTarget,
}

impl PendingProgram {
    /// The shell command to run (after `:!!` expansion).
    #[must_use]
    pub fn command(&self) -> &str {
        &self.command
    }

    /// Takes the stdin text to feed to the program (`Some` for `:[range]!`).
    pub fn take_input(&mut self) -> Option<String> {
        self.input.take()
    }
}

/// Where a finished program's output goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProgramTarget {
    Show,
    Filter {
        buffer_id: BufferId,
        version: BufferVersion,
        rows: (usize, usize),
    },
    Read {
        buffer_id: BufferId,
        version: BufferVersion,
        to: usize,
    },
}

/// Runs programs for the engine, which starts none itself.
pub trait ProgramRunner: Send + Sync {
    /// Runs `command` with the user's shell, waits for it and returns what it
    /// printed. Without `input` the program reads nothing.
    ///
    /// # Errors
    /// When the program could not start.
    fn run(&self, command: &str, input: Option<String>) -> Result<ProgramOutput, String>;
}

/// What a program did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramOutput {
    /// What it printed, errors included.
    pub printed: Vec<u8>,
    /// How it ended.
    pub ended: ProgramEnd,
}

/// How a program ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramEnd {
    /// By itself, with this exit code.
    Code(i32),
    /// A signal ended it.
    Killed,
    /// The user stopped it with `<C-c>`.
    Stopped,
    /// It asked for the keyboard, which it doesn't get, and was stopped.
    WantedKeyboard,
    /// It printed more than Ruvi keeps, and was stopped.
    TooMuch,
}

impl ProgramEnd {
    /// What to tell the user, or `None` when all went well.
    fn problem(self) -> Option<String> {
        Some(match self {
            Self::Code(0) => return None,
            Self::Code(code) => format!("The program ended with code {code}"),
            Self::Killed => "The program was killed".to_owned(),
            Self::Stopped => "Stopped with Ctrl-C".to_owned(),
            Self::WantedKeyboard => {
                "Stopped: the program asked for the keyboard, use a terminal for it".to_owned()
            }
            Self::TooMuch => "Stopped: the program printed too much".to_owned(),
        })
    }
}

/// The start of what a program that failed said, on one line.
fn first_line(printed: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(printed);
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(line.chars().take(QUOTED_CHARS).collect())
}

/// What the program printed as lines for the file, without the last newline.
/// `None` when it printed nothing.
fn printed_lines(output: ProgramOutput) -> Result<Option<String>, ModalError> {
    if let Some(problem) = output.ended.problem() {
        let said = first_line(&output.printed).map_or_else(String::new, |line| format!(": {line}"));
        return Err(ModalError::Program(format!(
            "The text was not changed. {problem}{said}"
        )));
    }
    let mut text = String::from_utf8(output.printed).map_err(|_| {
        ModalError::Program(
            "The text was not changed. The program printed something that is not text".to_owned(),
        )
    })?;
    if text.is_empty() {
        return Ok(None);
    }
    if text.split_terminator('\n').all(|line| line.ends_with('\r')) {
        text = text.replace("\r\n", "\n");
    }
    if text.ends_with('\n') {
        text.pop();
    }
    Ok(Some(text))
}

impl ModalEngine {
    /// Sets what runs programs synchronously. Without one (or
    /// [`Self::enable_async_programs`]), `:!` is refused.
    pub fn set_program_runner(&mut self, runner: Box<dyn ProgramRunner>) {
        self.ex_run.programs.runner = Some(runner);
    }

    /// Tells the engine that the host runs validated programs asynchronously
    /// via [`PROGRAM_START_COMMAND`], [`Self::take_pending_program`], and
    /// [`Self::finish_program`].
    pub const fn enable_async_programs(&mut self) {
        self.ex_run.programs.async_host = true;
    }

    /// Takes the validated program parked by [`PROGRAM_START_COMMAND`].
    pub fn take_pending_program(&mut self) -> Option<PendingProgram> {
        self.ex_run.programs.pending.take()
    }

    /// What the last `:!` printed, for the host to show.
    pub fn take_program_output(&mut self) -> Option<String> {
        self.ex_run.programs.output.take()
    }

    /// Whether a program ran since the last call. It may have written on the
    /// terminal, past what Ruvi keeps of its output.
    pub fn take_program_ran(&mut self) -> bool {
        std::mem::take(&mut self.ex_run.programs.ran)
    }

    /// Finishes an asynchronous program previously returned by
    /// [`Self::take_pending_program`]. Commits filter/read edits as a single
    /// undo step, or opens [`PROGRAM_OUTPUT_COMMAND`] for `:!`.
    ///
    /// # Errors
    /// Returns [`ModalError::Program`] when the program failed, was stopped, or
    /// the target buffer changed while it ran, leaving buffer text unchanged.
    pub fn finish_program(
        &mut self,
        pending: PendingProgram,
        result: Result<ProgramOutput, String>,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let PendingProgram {
            command, target, ..
        } = pending;
        let outcome = self.finish_program_inner(&command, target, result, editor);
        if let Err(err) = &outcome {
            self.drop_queued_ex();
            self.show_error(err.to_string());
        }
        outcome
    }

    pub(crate) fn run_program(
        &mut self,
        ProgramCommand { op, command, typed }: ProgramCommand,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        if !typed.yes() {
            return Err(ModalError::Program(
                "Programs run only from a line you type at the : prompt".to_owned(),
            ));
        }
        let command = self.with_last_program(command)?;
        let note = names_file_with_percent(&command).then_some(PERCENT_NOTE);
        let pending = match self.prepare_program(op, command, editor) {
            Ok(pending) => pending,
            Err(ModalError::Program(message)) => {
                return Err(ModalError::Program(joined(&message, note)));
            }
            Err(err) => return Err(err),
        };
        if self.ex_run.programs.async_host {
            self.ex_run.programs.pending = Some(pending);
            return Ok(DispatchOutcome::Custom(CommandId::new(
                PROGRAM_START_COMMAND,
            )));
        }
        let PendingProgram {
            command,
            input,
            target,
        } = pending;
        let result = self.run_sync_program(&command, input);
        self.finish_program_inner(&command, target, result, editor)
    }

    fn prepare_program(
        &self,
        op: ProgramOp,
        command: String,
        editor: &EditorState,
    ) -> Result<PendingProgram, ModalError> {
        let (input, target) = match op {
            ProgramOp::Show => (None, ProgramTarget::Show),
            ProgramOp::Filter(range) => {
                refuse_scratch(editor)?;
                let rows = self.rows_and_folds(Some(&range), editor)?;
                let mut input = text_of(rows, editor.active_buffer());
                input.push('\n');
                (
                    Some(input),
                    ProgramTarget::Filter {
                        buffer_id: editor.active_buffer_id(),
                        version: editor.active_buffer().version(),
                        rows,
                    },
                )
            }
            ProgramOp::Read(range) => {
                refuse_scratch(editor)?;
                let to = self.row_below(range.as_ref(), editor)?;
                (
                    None,
                    ProgramTarget::Read {
                        buffer_id: editor.active_buffer_id(),
                        version: editor.active_buffer().version(),
                        to,
                    },
                )
            }
        };
        Ok(PendingProgram {
            command,
            input,
            target,
        })
    }

    fn finish_program_inner(
        &mut self,
        command: &str,
        target: ProgramTarget,
        result: Result<ProgramOutput, String>,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let note = names_file_with_percent(command).then_some(PERCENT_NOTE);
        let outcome = self.as_one_change(editor, |engine, editor| {
            let output = result.map_err(ModalError::Program)?;
            match target {
                ProgramTarget::Show => Ok(engine.finish_show(&output)),
                ProgramTarget::Filter {
                    buffer_id,
                    version,
                    rows,
                } => engine.finish_filter(buffer_id, version, rows, output, editor),
                ProgramTarget::Read {
                    buffer_id,
                    version,
                    to,
                } => engine.finish_read(buffer_id, version, to, output, editor),
            }
        });
        match outcome {
            Err(ModalError::Program(message)) => Err(ModalError::Program(joined(&message, note))),
            Err(err) => Err(err),
            Ok(message) => {
                let message = joined(message.as_deref().unwrap_or_default(), note);
                if message.is_empty() {
                    self.status_message.clear();
                } else {
                    self.status_message.show(message);
                }
                Ok(match self.ex_run.programs.output {
                    Some(_) => DispatchOutcome::Custom(CommandId::new(PROGRAM_OUTPUT_COMMAND)),
                    None => DispatchOutcome::Continue,
                })
            }
        }
    }

    /// `:!!` is the last program again, and what follows is added to it.
    fn with_last_program(&mut self, command: String) -> Result<String, ModalError> {
        let command = match command.strip_prefix('!') {
            None => command,
            Some(added) => {
                let last = self.ex_run.programs.last.as_deref();
                let last =
                    last.ok_or_else(|| ModalError::Program("E34: No previous command".to_owned()))?;
                format!("{last}{added}")
            }
        };
        self.ex_run.programs.last = Some(command.clone());
        Ok(command)
    }

    fn run_sync_program(
        &mut self,
        command: &str,
        input: Option<String>,
    ) -> Result<ProgramOutput, String> {
        let programs = &mut self.ex_run.programs;
        let runner = programs
            .runner
            .as_ref()
            .ok_or_else(|| "Programs can't be run from here".to_owned())?;
        programs.ran = true;
        runner.run(command, input)
    }

    fn finish_show(&mut self, output: &ProgramOutput) -> Option<String> {
        let problem = output.ended.problem();
        let text = String::from_utf8_lossy(&output.printed);
        if text.trim().is_empty() {
            return problem.or_else(|| Some("The program printed nothing".to_owned()));
        }
        self.ex_run.programs.output = Some(text.into_owned());
        problem
    }

    fn finish_filter(
        &mut self,
        buffer_id: BufferId,
        version: BufferVersion,
        rows: (usize, usize),
        output: ProgramOutput,
        editor: &mut EditorState,
    ) -> Result<Option<String>, ModalError> {
        let printed = printed_lines(output)?;
        check_target_buffer(editor, buffer_id, version)?;
        let buf = editor.active_buffer();
        let edit = match printed {
            Some(text) => replace_lines(&text, rows, buf),
            None => remove_lines(rows, buf),
        };
        commit(vec![edit], editor)?;
        self.first_non_blank_of(rows.0, editor);
        Ok(None)
    }

    fn finish_read(
        &mut self,
        buffer_id: BufferId,
        version: BufferVersion,
        to: usize,
        output: ProgramOutput,
        editor: &mut EditorState,
    ) -> Result<Option<String>, ModalError> {
        let Some(text) = printed_lines(output)? else {
            return Ok(Some("The program printed nothing".to_owned()));
        };
        check_target_buffer(editor, buffer_id, version)?;
        let edit = insert_lines(&text, to, editor.active_buffer());
        commit(vec![edit], editor)?;
        self.first_non_blank_of(to + text.matches('\n').count(), editor);
        Ok(None)
    }
}

/// Ensures the buffer targeted by `:[range]!` or `:r !` is still active and
/// unmodified since the command started.
fn check_target_buffer(
    editor: &EditorState,
    buffer_id: BufferId,
    version: BufferVersion,
) -> Result<(), ModalError> {
    let Some(buf) = editor.buffer(buffer_id) else {
        return Err(ModalError::Program(
            "The text was not changed. The buffer was closed".to_owned(),
        ));
    };
    if editor.active_buffer_id() != buffer_id || buf.version() != version {
        return Err(ModalError::Program(
            "The text was not changed. The buffer changed while the program ran".to_owned(),
        ));
    }
    refuse_scratch(editor)
}

/// Fails before the program runs, not after.
fn refuse_scratch(editor: &EditorState) -> Result<(), ModalError> {
    if editor.is_scratch(editor.active_buffer_id()) {
        return Err(TxError::NotModifiable.into());
    }
    Ok(())
}

fn joined(message: &str, note: Option<&str>) -> String {
    match note {
        Some(note) if message.is_empty() => note.to_owned(),
        Some(note) => format!("{message}. {note}"),
        None => message.to_owned(),
    }
}
