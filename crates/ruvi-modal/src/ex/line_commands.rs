//! Parsing the commands that work on lines: `:d`, `:y`, `:m`, `:t`, `:>`,
//! `:<`, `:j`, `:pu`, `:r`, `:norm`, `:sort`, `:ret`, `:g`, `:v`, `:&` and a range
//! alone.

use ruvi_core::registers::RegisterName;

use super::range::{parse_leading_range, parse_line_addr};
use super::sort::SortSpec;
use super::{LineAddr, LineRange, SubstituteFlags, parse_substitute_flags};
use super::{file_name, scan_delimited_segment, split_bar};
use crate::actions::{ExCommand, ModalError};

/// A command on a range of lines.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LineCommand {
    /// The lines; `None` is the command's own default.
    pub range: Option<LineRange>,
    /// What to do with them.
    pub op: LineOp,
}

impl LineCommand {
    /// `&`: the last `:s` again on `lines` lines, with its flags.
    pub(crate) fn repeat_substitute(lines: usize) -> Self {
        let last = isize::try_from(lines.saturating_sub(1)).unwrap_or(isize::MAX);
        let range = (last > 0).then(|| {
            let end = LineAddr::Offset(Box::new(LineAddr::Current), last);
            LineRange::Span(LineAddr::Current, end)
        });
        Self::repeat(range, false)
    }

    /// `g&`: the last `:s` again on the whole file, with the last search.
    pub(crate) fn repeat_substitute_everywhere() -> Self {
        Self::repeat(Some(LineRange::WholeBuffer), true)
    }

    fn repeat(range: Option<LineRange>, last_search: bool) -> Self {
        let op = LineOp::Repeat(RepeatSubstitute {
            last_search,
            keep_flags: true,
            flags: SubstituteFlags::default(),
        });
        Self { range, op }
    }
}

/// What a [`LineCommand`] does.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LineOp {
    /// `:12`: go to the last line of the range.
    GoTo,
    /// `:d [register] [count]`.
    Delete(Option<RegisterName>, Option<usize>),
    /// `:y [register] [count]`.
    Yank(Option<RegisterName>, Option<usize>),
    /// `:m {address}`.
    Move(LineAddr),
    /// `:t {address}`.
    Copy(LineAddr),
    /// `:>` and `:<`, one level for each sign.
    Shift {
        /// `:>`.
        right: bool,
        /// How many signs were typed.
        levels: usize,
        /// Lines from the last one of the range.
        count: Option<usize>,
    },
    /// `:j[!] [count]`.
    Join {
        /// `!`: leave the blanks as they are.
        keep_blanks: bool,
        /// Lines from the last one of the range.
        count: Option<usize>,
    },
    /// `:pu[!] [register]`.
    Put {
        /// `!`: above the line.
        above: bool,
        /// The register, or the unnamed one.
        register: Option<RegisterName>,
    },
    /// `:r [file]`: put a file below the line; `None` is the one being edited.
    ReadFile(Option<String>),
    /// `:norm[!] {keys}`.
    Normal {
        /// The keys, one for each character.
        keys: String,
        /// Your own shortcuts work in them (no `!`).
        remap: bool,
    },
    /// `:sort`.
    Sort(SortSpec),
    /// `:ret[!] [tab width]`.
    Retab {
        /// `!`: spaces too, not only blanks with a tab in them.
        spaces: bool,
        /// The tab width from now on.
        tabstop: Option<usize>,
    },
    /// `:g/pattern/command` and `:v/pattern/command`.
    Global {
        /// Run on the lines that don't match (`:v`, `:g!`).
        invert: bool,
        /// What to look for; empty is the last search.
        pattern: String,
        /// What to run on each line, `|` included.
        command: String,
    },
    /// `:s` without a pattern, `:&`, `:&&` and `:~`.
    Repeat(RepeatSubstitute),
}

/// Which parts of the last `:substitute` a repeat keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RepeatSubstitute {
    /// Look for the last search, not for what `:s` replaced (`:~`, `g&`).
    pub last_search: bool,
    /// Keep its flags too (`:&&`).
    pub keep_flags: bool,
    /// The flags typed this time.
    pub flags: SubstituteFlags,
}

/// The widest tab that `tabstop` takes.
const MAX_TABSTOP: usize = 64;

/// Names with the fewest letters that stand for them.
const NAMES: &[(&str, usize)] = &[
    ("delete", 1),
    ("yank", 1),
    ("move", 1),
    ("t", 1),
    ("copy", 2),
    ("join", 1),
    ("put", 2),
    ("read", 1),
    ("normal", 4),
    ("sort", 3),
    ("retab", 3),
    ("global", 1),
    ("vglobal", 1),
];

fn invalid(message: &str) -> ModalError {
    ModalError::InvalidCommandArgs(message.to_owned())
}

/// The full name of a typed line command, in any case.
fn full_name(typed: &str) -> Option<&'static str> {
    let typed = typed.to_ascii_lowercase();
    NAMES
        .iter()
        .find(|(name, min)| typed.len() >= *min && name.starts_with(&typed))
        .map(|&(name, _)| name)
}

/// Parses `body` when it is a line command: the command, and what follows a
/// `|`. `None` when it is another kind of command.
pub(super) fn try_parse(body: &str) -> Option<Result<(ExCommand, &str), ModalError>> {
    let (range, rest) = match parse_leading_range(body) {
        Ok(parsed) => parsed,
        Err(err) => return Some(Err(err)),
    };
    let rest = rest.trim_start();
    let parsed = if rest.is_empty() || rest.starts_with('|') {
        range.as_ref()?;
        Ok((LineOp::GoTo, rest.strip_prefix('|').unwrap_or(rest)))
    } else if rest.starts_with(['>', '<']) {
        parse_shift(rest)
    } else if rest.starts_with(['&', '~']) {
        parse_repeat(rest)
    } else {
        let len = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        let Some(name) = full_name(&rest[..len]) else {
            // Any other command takes no range.
            range.as_ref()?;
            return Some(Err(if len == 0 {
                ModalError::UnknownCommand(rest.to_owned())
            } else {
                invalid("E481: No range allowed")
            }));
        };
        parse_named(name, &rest[len..])
    };
    Some(parsed.map(|(op, tail)| (ExCommand::Lines(Box::new(LineCommand { range, op })), tail)))
}

fn parse_named<'a>(name: &str, args: &'a str) -> Result<(LineOp, &'a str), ModalError> {
    let bang = args.starts_with('!');
    let args = args.strip_prefix('!').unwrap_or(args);
    if bang
        && !matches!(
            name,
            "join" | "put" | "normal" | "sort" | "retab" | "global"
        )
    {
        return Err(invalid("E477: No ! allowed"));
    }
    match name {
        // These take the rest of the line, `|` included.
        "normal" => {
            let keys = args.trim_start().to_owned();
            if keys.is_empty() {
                return Err(invalid("E471: Argument required"));
            }
            return Ok((LineOp::Normal { keys, remap: !bang }, ""));
        }
        "global" | "vglobal" => return Ok((parse_global(args, bang || name == "vglobal")?, "")),
        "sort" => {
            return SortSpec::parse(args, bang).map(|(spec, tail)| (LineOp::Sort(spec), tail));
        }
        _ => {}
    }
    let (args, tail) = split_bar(args);
    let args = args.trim();
    let op = match name {
        "delete" | "yank" => {
            let (register, args) = parse_register(args)?;
            let count = parse_count(args)?;
            if name == "delete" {
                LineOp::Delete(register, count)
            } else {
                LineOp::Yank(register, count)
            }
        }
        "join" => LineOp::Join {
            keep_blanks: bang,
            count: parse_count(args)?,
        },
        "retab" => LineOp::Retab {
            spaces: bang,
            tabstop: parse_tabstop(args)?,
        },
        "read" => LineOp::ReadFile((!args.is_empty()).then(|| file_name(args))),
        "put" => {
            let (register, args) = parse_register(args)?;
            no_more(args)?;
            LineOp::Put {
                above: bang,
                register,
            }
        }
        _ => {
            let (to, args) =
                parse_line_addr(args)?.ok_or_else(|| invalid("E14: Invalid address"))?;
            no_more(args)?;
            if name == "move" {
                LineOp::Move(to)
            } else {
                LineOp::Copy(to)
            }
        }
    };
    Ok((op, tail))
}

fn no_more(args: &str) -> Result<(), ModalError> {
    if args.trim().is_empty() {
        return Ok(());
    }
    Err(ModalError::InvalidCommandArgs(format!(
        "E488: Trailing characters: {}",
        args.trim()
    )))
}

fn parse_register(args: &str) -> Result<(Option<RegisterName>, &str), ModalError> {
    let Some(name) = args.chars().next().filter(|c| !c.is_ascii_digit()) else {
        return Ok((None, args));
    };
    let register = RegisterName::parse(name).ok_or(ModalError::InvalidRegister(name))?;
    Ok((Some(register), &args[name.len_utf8()..]))
}

fn parse_count(args: &str) -> Result<Option<usize>, ModalError> {
    let args = args.trim();
    let len = args.bytes().take_while(u8::is_ascii_digit).count();
    no_more(&args[len..])?;
    if len == 0 {
        return Ok(None);
    }
    match args[..len].parse().unwrap_or(usize::MAX) {
        0 => Err(invalid("E939: Positive count required")),
        count => Ok(Some(count)),
    }
}

/// The tab width of `:retab`; 0 keeps the one there is, as in Vim.
fn parse_tabstop(args: &str) -> Result<Option<usize>, ModalError> {
    if args.is_empty() {
        return Ok(None);
    }
    match args.parse() {
        Ok(0) => Ok(None),
        Ok(width) if width <= MAX_TABSTOP => Ok(Some(width)),
        _ => Err(ModalError::InvalidCommandArgs(format!(
            "E475: Invalid argument: {args}"
        ))),
    }
}

fn parse_shift(text: &str) -> Result<(LineOp, &str), ModalError> {
    let (text, tail) = split_at_bar(text);
    let sign = text.chars().next().unwrap_or('>');
    let signs = text
        .find(|c: char| c != sign && !c.is_whitespace())
        .unwrap_or(text.len());
    let op = LineOp::Shift {
        right: sign == '>',
        levels: text[..signs].matches(sign).count(),
        count: parse_count(&text[signs..])?,
    };
    Ok((op, tail))
}

fn split_at_bar(text: &str) -> (&str, &str) {
    text.split_once('|').unwrap_or((text, ""))
}

fn parse_repeat(text: &str) -> Result<(LineOp, &str), ModalError> {
    let last_search = text.starts_with('~');
    parse_repeat_flags(&text[1..], last_search)
}

/// The flags of a `:s` without a pattern: `&` first keeps the last ones.
pub(super) fn parse_repeat_flags(
    flags: &str,
    last_search: bool,
) -> Result<(LineOp, &str), ModalError> {
    let (flags, tail) = split_at_bar(flags);
    let flags = flags.trim();
    let added = flags.strip_prefix('&');
    let repeat = RepeatSubstitute {
        last_search,
        keep_flags: added.is_some(),
        flags: parse_substitute_flags(added.unwrap_or(flags))?,
    };
    Ok((LineOp::Repeat(repeat), tail))
}

fn parse_global(args: &str, invert: bool) -> Result<LineOp, ModalError> {
    let args = args.trim_start();
    let delimiter = args
        .chars()
        .next()
        .ok_or_else(|| invalid("E148: Regular expression missing from :global"))?;
    if delimiter.is_alphanumeric() || matches!(delimiter, '\\' | '"' | '|') {
        return Err(invalid(
            "E146: Regular expressions can't be delimited by letters",
        ));
    }
    let (pattern, command, _) = scan_delimited_segment(&args[delimiter.len_utf8()..], delimiter);
    let command = command.trim_start();
    if command.is_empty() {
        return Err(invalid(":g needs a command to run, as in :g/text/d"));
    }
    Ok(LineOp::Global {
        invert,
        pattern,
        command: command.to_owned(),
    })
}
