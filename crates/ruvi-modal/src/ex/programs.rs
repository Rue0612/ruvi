//! Parsing the commands that run a program: `:!`, `:[range]!`, `:r !` and `:w !`,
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
    /// `:[range]w !`: give it these lines, or all, and show what it prints.
    Write(Option<LineRange>),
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
        let args = &rest[len..];
        if name.is_empty() {
            return None;
        } else if "read".starts_with(&name) {
            let command = args.trim_start().strip_prefix('!')?;
            (ProgramOp::Read(range), command)
        } else if "write".starts_with(&name) {
            // `:w!cmd` forces a save, so the `!` of a program comes after it.
            let forced = args.strip_prefix('!');
            if forced.is_none() && !args.starts_with(char::is_whitespace) {
                return None;
            }
            let command = forced.unwrap_or(args).trim_start().strip_prefix('!')?;
            (ProgramOp::Write(range), command)
        } else {
            return None;
        }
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
    fn a_save_is_told_from_a_program() {
        for line in ["w", "w!", "w a!", "w! a", "write a", "r a", "wa", "wq!"] {
            assert!(!ExCommand::parse(line).unwrap().runs_program(), "{line}");
        }
        for line in ["w !", "w!!", "r !", "!"] {
            let error = ExCommand::parse(line).unwrap_err().to_string();
            assert!(error.contains("E471"), "{line}: {error}");
        }
        assert!(ExCommand::parse("w!wc").is_err());
    }

    #[test]
    fn nothing_parsed_from_text_may_run_a_program() {
        for line in [
            "!ls",
            "%!sort",
            "r !date",
            "r!date",
            "w !wc",
            "2w !wc",
            "w! !wc",
            "w!!wc",
            "WRITE !wc",
            "confirm !ls",
            "confirm w !wc",
        ] {
            let command = ExCommand::parse(line).unwrap();
            assert!(command.runs_program(), "{line}");
            assert_eq!(command, command.clone().typed(Typed::default()), "{line}");
        }
    }
}
