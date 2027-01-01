//! Parsing the commands that run a program: `:!`, `:[range]!` and `:r !`,
//! and what `:cd` and `:pwd` parse to.

use super::range::parse_leading_range;
use super::{ExCommand, LineRange, ModalError};

/// Whether the user typed the command line at the `:` prompt and pressed
/// `<CR>`. Only the engine can say so: a program runs from no other place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Typed(bool);

impl Typed {
    pub(crate) const fn new(typed: bool) -> Self {
        Self(typed)
    }

    pub(crate) const fn yes(self) -> bool {
        self.0
    }
}

/// A command about the working directory.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DirCommand {
    /// `:cd [folder]`.
    Change(Option<String>),
    /// `:pwd`.
    Print,
}

/// A command that runs a program.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProgramCommand {
    /// What happens with what it prints.
    pub(crate) op: ProgramOp,
    /// What the shell runs, as typed.
    pub(crate) command: String,
    pub(crate) typed: Typed,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ProgramOp {
    /// `:!`: show it.
    Show,
    /// `:[range]!`: give it these lines and put what it prints there.
    Filter(LineRange),
    /// `:[range]r !`: put it below the line.
    Read(Option<LineRange>),
}

impl ExCommand {
    /// The command, allowed to run programs when `typed`.
    pub(crate) fn typed(self, typed: Typed) -> Self {
        match self {
            Self::Program(mut program) => {
                program.typed = typed;
                Self::Program(program)
            }
            Self::Sequence { first, rest, .. } => Self::Sequence {
                first: Box::new(first.typed(typed)),
                rest,
                typed,
            },
            Self::Confirm(inner) => Self::Confirm(Box::new(inner.typed(typed))),
            other => other,
        }
    }

    /// Whether the command, or the first of several, runs a program.
    #[must_use]
    pub fn runs_program(&self) -> bool {
        match self {
            Self::Program(_) => true,
            Self::Sequence { first: inner, .. } | Self::Confirm(inner) => inner.runs_program(),
            _ => false,
        }
    }
}

/// Parses `body` when it runs a program. The program takes the whole line,
/// `|` included. `None` when it is another kind of command.
pub(super) fn try_parse(body: &str) -> Option<Result<ExCommand, ModalError>> {
    let (range, rest) = parse_leading_range(body).ok()?;
    let rest = rest.trim_start();
    let (op, command) = if let Some(command) = rest.strip_prefix('!') {
        (range.map_or(ProgramOp::Show, ProgramOp::Filter), command)
    } else {
        let len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        let name = rest[..len].to_ascii_lowercase();
        if name.is_empty() || !"read".starts_with(&name) {
            return None;
        }
        let Some(command) = rest[len..].trim_start().strip_prefix('!') else {
            return Some(Err(ModalError::InvalidCommandArgs(
                "`:r` reads only what a program prints, as in `:r !date`".to_owned(),
            )));
        };
        (ProgramOp::Read(range), command)
    };
    let command = command.trim();
    if command.is_empty() {
        return Some(Err(ModalError::InvalidCommandArgs(
            "E471: Argument required".to_owned(),
        )));
    }
    Some(Ok(ExCommand::Program(Box::new(ProgramCommand {
        op,
        command: command.to_owned(),
        typed: Typed::default(),
    }))))
}

/// Whether `command` has a `%` that Vim would replace with the file's name
/// and that stands for nothing else here: a word of its own, or one with a
/// modifier such as `%:h`. The `%` of `date +%F` is the program's.
pub(crate) fn names_file_with_percent(command: &str) -> bool {
    command
        .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ';' | '|' | '&' | '<' | '>'))
        .any(|word| word == "%" || word.starts_with("%:"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percent_for_the_file_is_told_from_one_of_the_program() {
        for command in ["cat %", "wc -l '%'", "ls %:h", "cat <%", "make && cat %"] {
            assert!(names_file_with_percent(command), "{command}");
        }
        for command in ["date +%F", "printf '%s' a", "echo 50%", r"echo \%", "ls"] {
            assert!(!names_file_with_percent(command), "{command}");
        }
    }

    #[test]
    fn nothing_parsed_from_text_may_run_a_program() {
        for line in ["!ls", "%!sort", "r !date", "confirm !ls"] {
            let command = ExCommand::parse(line).unwrap();
            assert!(command.runs_program(), "{line}");
            assert_eq!(command, command.clone().typed(Typed::default()), "{line}");
        }
    }
}
