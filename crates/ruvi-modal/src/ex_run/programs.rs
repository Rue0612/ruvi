//! Running a program from the command line: `:!`, `:[range]!` and `:r !`.

use ruvi_core::tx::TxError;

use super::lines::{commit, insert_lines, remove_lines, replace_lines, text_of};
use super::*;
use crate::ex::{ProgramCommand, ProgramOp, names_file_with_percent};

/// Said when a `%` reached the program as it is.
const PERCENT_NOTE: &str = "Ruvi doesn't put the file's name in place of %";
/// Longest part of what a failed program said that its message quotes.
const QUOTED_CHARS: usize = 200;

/// Custom command id of a `:!` whose output waits to be shown.
pub const PROGRAM_OUTPUT_COMMAND: &str = "program.output";

/// What the engine keeps for programs.
#[derive(Default)]
pub(super) struct Programs {
    runner: Option<Box<dyn ProgramRunner>>,
    /// The last command, for `:!!`.
    last: Option<String>,
    output: Option<String>,
    /// Whether one ran since the host last asked.
    ran: bool,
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
    /// Sets what runs programs. Without one, `:!` is refused.
    pub fn set_program_runner(&mut self, runner: Box<dyn ProgramRunner>) {
        self.ex_run.programs.runner = Some(runner);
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
        let result = self.as_one_change(editor, |engine, editor| match op {
            ProgramOp::Show => engine.show_program(&command),
            ProgramOp::Filter(range) => engine.filter_lines(&range, &command, editor),
            ProgramOp::Read(range) => engine.read_program(range.as_ref(), &command, editor),
        });
        let note = names_file_with_percent(&command).then_some(PERCENT_NOTE);
        match result {
            Err(ModalError::Program(message)) => Err(ModalError::Program(joined(&message, note))),
            Err(err) => Err(err),
            Ok(message) => {
                let message = joined(message.as_deref().unwrap_or_default(), note);
                if !message.is_empty() {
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

    fn start_program(
        &mut self,
        command: &str,
        input: Option<String>,
    ) -> Result<ProgramOutput, ModalError> {
        let programs = &mut self.ex_run.programs;
        let runner = programs
            .runner
            .as_ref()
            .ok_or_else(|| ModalError::Program("Programs can't be run from here".to_owned()))?;
        programs.ran = true;
        runner.run(command, input).map_err(ModalError::Program)
    }

    fn show_program(&mut self, command: &str) -> Result<Option<String>, ModalError> {
        let output = self.start_program(command, None)?;
        let problem = output.ended.problem();
        let text = String::from_utf8_lossy(&output.printed);
        if text.trim().is_empty() {
            return Ok(problem.or_else(|| Some("The program printed nothing".to_owned())));
        }
        self.ex_run.programs.output = Some(text.into_owned());
        Ok(problem)
    }

    fn filter_lines(
        &mut self,
        range: &LineRange,
        command: &str,
        editor: &mut EditorState,
    ) -> Result<Option<String>, ModalError> {
        refuse_scratch(editor)?;
        let rows = self.rows_and_folds(Some(range), editor)?;
        let mut input = text_of(rows, editor.active_buffer());
        input.push('\n');
        let output = self.start_program(command, Some(input))?;
        let buf = editor.active_buffer();
        let edit = match printed_lines(output)? {
            Some(text) => replace_lines(&text, rows, buf),
            None => remove_lines(rows, buf),
        };
        commit(vec![edit], editor)?;
        self.first_non_blank_of(rows.0, editor);
        Ok(None)
    }

    fn read_program(
        &mut self,
        range: Option<&LineRange>,
        command: &str,
        editor: &mut EditorState,
    ) -> Result<Option<String>, ModalError> {
        refuse_scratch(editor)?;
        let to = self.row_below(range, editor)?;
        let output = self.start_program(command, None)?;
        let Some(text) = printed_lines(output)? else {
            return Ok(Some("The program printed nothing".to_owned()));
        };
        let edit = insert_lines(&text, to, editor.active_buffer());
        commit(vec![edit], editor)?;
        self.first_non_blank_of(to + text.matches('\n').count(), editor);
        Ok(None)
    }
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
