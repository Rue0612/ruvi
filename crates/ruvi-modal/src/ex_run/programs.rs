//! Running a program from the command line: `:!`, `:[range]!`, `:r !` and
//! `:w !`.

use ruvi_core::editor::BufferId;
use ruvi_core::tx::{BufferVersion, TxError};

use super::lines::{Rows, commit, insert_lines, remove_lines, replace_lines, text_of};
use super::*;
use crate::ex::{LineRange, ProgramCommand, ProgramOp, last_text_row, names_file_with_percent};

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
    /// Validated program waiting for [`ModalEngine::take_pending_program`].
    pending: Option<PendingProgram>,
    /// The last command, for `:!!`.
    last: Option<String>,
    output: Option<String>,
}

/// A validated `:!`, `:[range]!`, `:r !` or `:w !` command ready for the host to
/// run asynchronously. Can only be created by [`ModalEngine`] after `Typed`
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

    /// Takes the stdin text to feed to the program (`Some` for `:[range]!` and
    /// `:w !`).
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
    let text = String::from_utf8(output.printed).map_err(|_| {
        ModalError::Program(
            "The text was not changed. The program printed something that is not text".to_owned(),
        )
    })?;
    Ok(as_lines(text))
}

/// `text` as lines for the file, without the last newline. `None` for none.
pub(super) fn as_lines(mut text: String) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    if text.split_terminator('\n').all(|line| line.ends_with('\r')) {
        text = text.replace("\r\n", "\n");
    }
    if text.ends_with('\n') {
        text.pop();
    }
    Some(text)
}

impl ModalEngine {
    /// Takes the validated program parked by [`PROGRAM_START_COMMAND`].
    pub fn take_pending_program(&mut self) -> Option<PendingProgram> {
        self.ex_run.programs.pending.take()
    }

    /// What the last `:!` printed, for the host to show.
    pub fn take_program_output(&mut self) -> Option<String> {
        self.ex_run.programs.output.take()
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
        editor: &EditorState,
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
        self.ex_run.programs.pending = Some(pending);
        Ok(DispatchOutcome::Custom(CommandId::new(
            PROGRAM_START_COMMAND,
        )))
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
            ProgramOp::Write(range) => {
                let range = range.unwrap_or(LineRange::WholeBuffer);
                let rows = self.rows_and_folds(Some(&range), editor)?;
                let input = lines_to_write(rows, editor.active_buffer());
                (Some(input), ProgramTarget::Show)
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

/// The text of `rows` with a newline after each. The last line of the file
/// gets one that it doesn't have only when a save adds it (decision 0112).
fn lines_to_write(rows: Rows, buf: &Buffer) -> String {
    let mut text = text_of(rows, buf);
    let rope = buf.rope();
    let stays_open = rows.1 == last_text_row(buf)
        && !buf.options().insert_final_newline
        && rope.len_bytes() > 0
        && rope.byte(rope.len_bytes() - 1) != b'\n';
    if !stays_open {
        text.push('\n');
    }
    text
}

/// Fails before the program runs, not after.
pub(super) fn refuse_scratch(editor: &EditorState) -> Result<(), ModalError> {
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
