//! Ex command parsing, `:substitute` with `inccommand=split`, `:confirm`, and `:set` (`T2.4`).

mod bars;
mod home;
mod line_commands;
mod names;
mod preview;
mod programs;
mod range;
pub(crate) mod sort;
mod text_and_files;
mod typed_substitute;

pub(crate) use self::bars::{split_bar, without_colons};
use self::home::file_name;
pub(crate) use self::home::in_home;
pub use self::line_commands::{LineCommand, LineOp, RepeatSubstitute};
pub(crate) use self::names::lifecycle_command_id;
pub use self::names::{EX_COMMAND_NAMES, canonical_ex_name};
pub use self::preview::{
    SubstitutePreview, SubstitutePreviewLine, compute_substitute_preview,
    compute_substitute_preview_at,
};
pub use self::programs::{DirCommand, ProgramCommand, Typed};
pub(crate) use self::programs::{ProgramOp, names_file_with_percent};
pub(crate) use self::range::{Addresses, last_text_row};
pub use self::range::{LineAddr, LineRange, resolve_line_range};
pub use self::typed_substitute::parse_live_substitute;
pub(crate) use self::typed_substitute::typing_substitute;
pub(crate) use preview::{PreviewLimits, live_substitute};
use range::parse_leading_range;

use regex::Regex;
use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferRow, ByteIdx, CharIdx};
use ruvi_core::editor::{EditorState, ReplaceQuestion};
use ruvi_core::file_lines::line_count;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use crate::actions::{
    BoolOption, ExCommand, IncCommandMode, ModalError, NumberOption, SetOptionOp,
};
use crate::scopes::{KeyCode, KeyPress};
use crate::search::{SearchOptions, compile_search_regex};

/// Flags for `:substitute` (`g`, `i`, `I`, `c`, `n`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SubstituteFlags {
    /// Replace all occurrences on each line (`g`).
    pub global: bool,
    /// Force case-insensitive matching (`i`).
    pub case_insensitive: bool,
    /// Force case-sensitive matching (`I`).
    pub case_sensitive: bool,
    /// Confirm each replacement interactively (`c`).
    pub confirm: bool,
    /// Report match count without modifying buffer (`n`).
    pub count_only: bool,
}

/// Parsed `:substitute` command specification.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SubstituteSpec {
    /// Optional line range (`None` defaults to current line).
    pub range: Option<LineRange>,
    /// Search pattern (empty reuses last search pattern).
    pub pattern: String,
    /// Replacement template in Vim syntax (`&`, `\0`, `\1`..`\9`, `\n`, `\t`, `\\`, `\&`).
    pub replacement: String,
    /// Substitute flags.
    pub flags: SubstituteFlags,
}

/// Outcome returned by [`execute_substitute`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubstituteOutcome {
    /// Replacements were committed atomically in a single [`Transaction`].
    Applied {
        /// Total matches replaced.
        total_matches: usize,
        /// Number of modified lines.
        affected_lines: usize,
        /// Statusline summary message.
        message: String,
    },
    /// Count-only (`n` flag) finished without mutating the buffer.
    CountOnly {
        /// Total matches found.
        total_matches: usize,
        /// Number of lines containing matches.
        affected_lines: usize,
        /// Statusline summary message.
        message: String,
    },
    /// Confirm flag (`c`) requires interactive match-by-match confirmation.
    NeedsConfirm(ConfirmSubstituteSession),
}

/// A single candidate replacement inside a [`ConfirmSubstituteSession`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstituteCandidate {
    /// 0-based buffer row.
    pub row: BufferRow,
    /// Inclusive row-local byte start.
    pub line_byte_start: usize,
    /// Exclusive row-local byte end.
    pub line_byte_end: usize,
    /// Pre-edit absolute buffer byte start.
    pub abs_start: ByteIdx,
    /// Pre-edit absolute buffer byte end.
    pub abs_end: ByteIdx,
    /// Matched original text.
    pub original: String,
    /// Expanded replacement text.
    pub replacement: String,
}

/// Step result produced by [`ConfirmSubstituteSession::handle_key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmSubStep {
    /// Continue prompting for the next candidate.
    Continue,
    /// Session completed (commit accepted replacements).
    Done,
    /// Session cancelled/aborted after accepting any prior `y` choices.
    Quit,
}

/// Interactive `:s/.../.../c` match-by-match confirmation session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmSubstituteSession {
    candidates: Vec<SubstituteCandidate>,
    current_idx: usize,
    accepted_indices: Vec<usize>,
    cursor_before: CharIdx,
    finished: bool,
}

impl ConfirmSubstituteSession {
    /// Creates a new interactive confirmation session from precomputed candidates.
    #[must_use]
    pub fn new(candidates: Vec<SubstituteCandidate>, cursor_before: CharIdx) -> Self {
        let finished = candidates.is_empty();
        Self {
            candidates,
            current_idx: 0,
            accepted_indices: Vec::new(),
            cursor_before,
            finished,
        }
    }

    /// Returns all candidate matches.
    #[must_use]
    pub fn candidates(&self) -> &[SubstituteCandidate] {
        &self.candidates
    }

    /// Returns the currently highlighted candidate, if any remains.
    #[must_use]
    pub fn current_candidate(&self) -> Option<&SubstituteCandidate> {
        if self.finished {
            None
        } else {
            self.candidates.get(self.current_idx)
        }
    }

    /// Returns the `current_search_match` tuple `(row, start_byte, end_byte)` for UI highlighting.
    #[must_use]
    pub fn current_highlight(&self) -> Option<(BufferRow, usize, usize)> {
        self.current_candidate()
            .map(|c| (c.row, c.line_byte_start, c.line_byte_end))
    }

    /// Returns the 0-based index of the active candidate.
    #[must_use]
    pub const fn current_index(&self) -> usize {
        self.current_idx
    }

    /// Returns `true` when confirmation has finished.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.finished
    }

    /// What is asked about the active candidate, if any remains.
    #[must_use]
    pub fn question(&self) -> Option<ReplaceQuestion> {
        self.current_candidate().map(|candidate| ReplaceQuestion {
            replacement: candidate.replacement.clone(),
            at: self.current_idx + 1,
            total: self.candidates.len(),
        })
    }

    /// Processes a key press during `:s/.../.../c` confirmation (`y`/`n`/`a`/`q`/`l`/`<Esc>`).
    pub fn handle_key(&mut self, key: KeyPress) -> ConfirmSubStep {
        if self.finished {
            return ConfirmSubStep::Done;
        }

        match key.code {
            KeyCode::Char('y' | 'Y') if !key.modifiers.ctrl && !key.modifiers.alt => {
                self.accepted_indices.push(self.current_idx);
                self.advance();
                if self.finished {
                    ConfirmSubStep::Done
                } else {
                    ConfirmSubStep::Continue
                }
            }
            KeyCode::Char('n' | 'N') if !key.modifiers.ctrl && !key.modifiers.alt => {
                self.advance();
                if self.finished {
                    ConfirmSubStep::Done
                } else {
                    ConfirmSubStep::Continue
                }
            }
            KeyCode::Char('a' | 'A') if !key.modifiers.ctrl && !key.modifiers.alt => {
                for idx in self.current_idx..self.candidates.len() {
                    self.accepted_indices.push(idx);
                }
                self.current_idx = self.candidates.len();
                self.finished = true;
                ConfirmSubStep::Done
            }
            KeyCode::Char('l' | 'L') if !key.modifiers.ctrl && !key.modifiers.alt => {
                self.accepted_indices.push(self.current_idx);
                self.current_idx = self.candidates.len();
                self.finished = true;
                ConfirmSubStep::Done
            }
            KeyCode::Char('q' | 'Q') if !key.modifiers.ctrl && !key.modifiers.alt => {
                self.finished = true;
                ConfirmSubStep::Quit
            }
            KeyCode::Esc => {
                self.finished = true;
                ConfirmSubStep::Quit
            }
            KeyCode::Char('c') if key.modifiers.ctrl => {
                self.finished = true;
                ConfirmSubStep::Quit
            }
            _ => ConfirmSubStep::Continue,
        }
    }

    fn advance(&mut self) {
        self.current_idx += 1;
        if self.current_idx >= self.candidates.len() {
            self.finished = true;
        }
    }

    /// Commits all accepted candidate edits to `editor` as a single atomic [`Transaction`].
    pub fn commit(&self, editor: &mut EditorState) -> Result<SubstituteOutcome, ModalError> {
        if self.accepted_indices.is_empty() {
            return Ok(SubstituteOutcome::Applied {
                total_matches: 0,
                affected_lines: 0,
                message: "0 substitutions".to_owned(),
            });
        }

        let mut edits = Vec::with_capacity(self.accepted_indices.len());
        let mut affected_rows = std::collections::BTreeSet::new();
        let mut last_row = BufferRow(0);

        for &idx in &self.accepted_indices {
            let cand = &self.candidates[idx];
            affected_rows.insert(cand.row);
            last_row = cand.row;
            edits.push(Edit::new(
                cand.abs_start,
                cand.abs_end,
                cand.replacement.clone(),
            ));
        }

        let post_cursor = compute_post_edit_line_cursor(editor.active_buffer(), &edits, last_row.0);
        let cs = ChangeSet::from_edits(edits, editor.active_buffer().rope())?;
        let tx = Transaction::new(
            cs,
            Some(self.cursor_before),
            Some(post_cursor),
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx)?;

        let total_matches = self.accepted_indices.len();
        let affected_lines = affected_rows.len();
        let message = format_sub_summary(total_matches, affected_lines);

        Ok(SubstituteOutcome::Applied {
            total_matches,
            affected_lines,
            message,
        })
    }
}

/// Interactive confirmation choice for `:confirm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConfirmChoice {
    /// Save dirty target buffer(s) and continue (`[S]ave` / `y`).
    Save,
    /// Discard unsaved changes using force variant (`[D]iscard` / `n`).
    Discard,
    /// Cancel and return to Normal mode (`[C]ancel` / `<Esc>` / `<C-c>`).
    Cancel,
}

/// Interactive `:confirm` prompt substate (`[S]ave / [D]iscard / [C]ancel`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmPrompt {
    /// Prompt message shown in command-line / confirm banner.
    pub message: String,
    /// Pending command awaiting confirmation.
    pub pending: ExCommand,
    /// The file `pending` would close, when it closes only that one.
    pub closing: Option<ruvi_core::editor::BufferId>,
}

impl ConfirmPrompt {
    /// Creates a [`ConfirmPrompt`] for a dirty buffer and pending [`ExCommand`].
    #[must_use]
    pub fn for_dirty_command(pending: ExCommand, buffer_name: Option<&str>) -> Self {
        let label = buffer_name.unwrap_or("[No Name]");
        Self {
            message: format!("Save changes to \"{label}\"? [S]ave / [D]iscard / [C]ancel"),
            pending,
            closing: None,
        }
    }

    /// Interprets a single key press inside the `:confirm` prompt.
    #[must_use]
    pub const fn handle_key(key: KeyPress) -> Option<ConfirmChoice> {
        match key.code {
            KeyCode::Char('s' | 'S' | 'y' | 'Y') if !key.modifiers.ctrl && !key.modifiers.alt => {
                Some(ConfirmChoice::Save)
            }
            KeyCode::Char('d' | 'D' | 'n' | 'N') if !key.modifiers.ctrl && !key.modifiers.alt => {
                Some(ConfirmChoice::Discard)
            }
            KeyCode::Char('c' | 'C') if !key.modifiers.ctrl && !key.modifiers.alt => {
                Some(ConfirmChoice::Cancel)
            }
            KeyCode::Esc => Some(ConfirmChoice::Cancel),
            KeyCode::Char('c') if key.modifiers.ctrl => Some(ConfirmChoice::Cancel),
            _ => None,
        }
    }

    /// Converts a pending [`ExCommand`] into its discard/force equivalent.
    #[must_use]
    pub fn discard_variant(cmd: &ExCommand) -> ExCommand {
        match cmd {
            ExCommand::Quit => ExCommand::ForceQuit,
            ExCommand::QuitAll => ExCommand::ForceQuitAll,
            ExCommand::BufDelete { .. } => ExCommand::BufDelete { force: true },
            ExCommand::Edit(path) => ExCommand::EditForce(path.clone()),
            ExCommand::Confirm(inner) => Self::discard_variant(inner),
            other => other.clone(),
        }
    }
}

/// Parses an Ex command line (with or without leading `':'`) into an
/// [`ExCommand`]. With a `|` it is an [`ExCommand::Sequence`], whose rest is
/// parsed once the first command ran.
pub fn parse_ex_command(input: &str) -> Result<ExCommand, ModalError> {
    // Blanks at the end count for `:norm A ` and `:s/a/b `.
    let body = without_colons(input);
    if body.is_empty() {
        return Ok(ExCommand::NoOp);
    }
    // These read their own arguments, where a `|` may be text.
    if let Some(command) = programs::try_parse(body) {
        return command;
    }
    let own_arguments = try_parse_substitute_command(body)
        .or_else(|| line_commands::try_parse(body))
        .transpose()?;
    let (command, rest) = if let Some(parsed) = own_arguments {
        parsed
    } else if let Some(command) = parse_help_on_bar(body) {
        (command, "")
    } else {
        let (command, rest) = split_bar(body);
        (parse_plain_command(command.trim())?, rest)
    };
    if without_colons(rest).is_empty() {
        return Ok(command);
    }
    Ok(ExCommand::Sequence {
        first: Box::new(command),
        rest: rest.to_owned(),
        typed: Typed::default(),
    })
}

/// `:help |` is about the `|` itself.
fn parse_help_on_bar(body: &str) -> Option<ExCommand> {
    let (name, topic) = body.split_once(char::is_whitespace)?;
    let asks = matches!(&*canonical_ex_name(name), "h" | "help") && topic.trim() == "|";
    asks.then(|| ExCommand::Help(Some("|".to_owned())))
}

/// Parses one command that takes no range and has no `|` after it.
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn parse_plain_command(body: &str) -> Result<ExCommand, ModalError> {
    if body.is_empty() {
        return Ok(ExCommand::NoOp);
    }
    let (typed, rest) = match body.find(char::is_whitespace) {
        Some(idx) => (&body[..idx], body[idx..].trim()),
        None => (body, ""),
    };
    let cmd = &*canonical_ex_name(typed);
    if let Some(command) = text_and_files::try_parse(cmd, rest) {
        return command;
    }

    let no_args = |cmd_name: &str, rest_str: &str| -> Result<(), ModalError> {
        if rest_str.is_empty() {
            Ok(())
        } else {
            Err(ModalError::InvalidCommandArgs(format!(
                ":{cmd_name} does not accept arguments"
            )))
        }
    };

    let opt_arg = |rest_str: &str| -> Option<String> {
        if rest_str.is_empty() {
            None
        } else {
            Some(rest_str.to_owned())
        }
    };

    let opt_file = |rest_str: &str| opt_arg(rest_str).map(|name| file_name(&name));

    match cmd {
        "conf" | "confirm" => {
            if rest.is_empty() {
                return Err(ModalError::InvalidCommandArgs(
                    ":confirm requires a command".to_owned(),
                ));
            }
            let inner = parse_ex_command(rest)?;
            Ok(ExCommand::Confirm(Box::new(inner)))
        }
        "q" | "quit" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::Quit)
        }
        "q!" | "quit!" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::ForceQuit)
        }
        "qa" | "qall" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::QuitAll)
        }
        "qa!" | "qall!" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::ForceQuitAll)
        }
        "w" | "write" => Ok(ExCommand::Write(opt_file(rest))),
        "w!" | "write!" => Ok(ExCommand::ForceWrite(opt_file(rest))),
        "wq" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::WriteQuit)
        }
        "wq!" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::ForceWriteQuit)
        }
        "wa" | "wall" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::WriteAll)
        }
        "lsprename" => {
            let name = rest.trim();
            if name.is_empty() {
                return Err(ModalError::InvalidCommandArgs(
                    ":lsprename requires a new name".to_owned(),
                ));
            }
            Ok(ExCommand::LspRename(name.to_owned()))
        }
        "cd" | "cd!" | "chd" | "chdir" => {
            Ok(ExCommand::WorkingDir(DirCommand::Change(opt_arg(rest))))
        }
        "pw" | "pwd" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::WorkingDir(DirCommand::Print))
        }
        "trust" => Ok(ExCommand::Trust(opt_arg(rest))),
        "che" | "checkhealth" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::CheckHealth)
        }
        "lspinfo" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::LspInfo)
        }
        "lsprestart" => Ok(ExCommand::LspRestart(opt_arg(rest))),
        "plugins" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::Plugins)
        }
        "pluginrestart" => Ok(ExCommand::PluginRestart(opt_arg(rest))),
        "wqa" | "wqall" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::WriteQuitAll)
        }
        "x" | "xit" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::Exit)
        }
        "x!" | "xit!" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::ForceExit)
        }
        "cq" | "cquit" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::CQuit)
        }
        "noh" | "nohlsearch" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::NoHighlight)
        }
        "e" | "edit" => Ok(ExCommand::Edit(opt_file(rest))),
        "e!" | "edit!" => Ok(ExCommand::EditForce(opt_file(rest))),
        "bn" | "bnext" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::BufNext)
        }
        "bp" | "bprev" | "bprevious" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::BufPrev)
        }
        "bd" | "bdelete" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::BufDelete { force: false })
        }
        "bd!" | "bdelete!" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::BufDelete { force: true })
        }
        "mes" | "messages" => {
            if rest.is_empty() || rest == "clear" {
                Ok(ExCommand::Messages(rest == "clear"))
            } else {
                Err(ModalError::InvalidCommandArgs(format!(
                    ":{cmd} takes no argument or `clear`"
                )))
            }
        }
        "ls" | "buffers" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::BufList)
        }
        "sp" | "split" => Ok(ExCommand::Split(opt_file(rest))),
        "vs" | "vsplit" => Ok(ExCommand::VSplit(opt_file(rest))),
        "clo" | "close" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::Close)
        }
        "on" | "only" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::Only)
        }
        "tabnew" | "tabe" | "tabedit" => Ok(ExCommand::TabNew(opt_file(rest))),
        "pin" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::Pin)
        }
        "tabc" | "tabclose" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::TabClose)
        }
        "tabn" | "tabnext" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::TabNext)
        }
        "tabp" | "tabprev" | "tabprevious" | "tabN" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::TabPrev)
        }
        "cn" | "cnext" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::CNext)
        }
        "cp" | "cprev" | "cprevious" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::CPrev)
        }
        "cfir" | "cfirst" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::CFirst)
        }
        "cla" | "clast" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::CLast)
        }
        "cc" => {
            let idx = if rest.is_empty() {
                None
            } else {
                let parsed = rest.parse::<usize>().map_err(|_| {
                    ModalError::InvalidCommandArgs(format!("invalid :cc index: {rest}"))
                })?;
                Some(parsed)
            };
            Ok(ExCommand::CC(idx))
        }
        "cope" | "copen" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::COpen)
        }
        "ccl" | "cclose" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::CClose)
        }
        "lne" | "lnext" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::LNext)
        }
        "lp" | "lprev" | "lprevious" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::LPrev)
        }
        "lfir" | "lfirst" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::LFirst)
        }
        "lla" | "llast" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::LLast)
        }
        "ll" => {
            let idx = if rest.is_empty() {
                None
            } else {
                let parsed = rest.parse::<usize>().map_err(|_| {
                    ModalError::InvalidCommandArgs(format!("invalid :ll index: {rest}"))
                })?;
                Some(parsed)
            };
            Ok(ExCommand::LL(idx))
        }
        "lop" | "lopen" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::LOpen)
        }
        "lcl" | "lclose" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::LClose)
        }
        "diffthis" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::DiffThis)
        }
        "diffoff" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::DiffOff { all: false })
        }
        "diffoff!" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::DiffOff { all: true })
        }
        "diffs" | "diffsplit" => {
            if rest.is_empty() {
                return Err(ModalError::InvalidCommandArgs(format!(
                    ":{cmd} requires a file path"
                )));
            }
            Ok(ExCommand::DiffSplit(file_name(rest)))
        }
        "windo" => {
            if rest.is_empty() {
                Err(ModalError::InvalidCommandArgs(
                    ":windo requires a command".to_owned(),
                ))
            } else if canonical_ex_name(rest) == "diffthis" {
                Ok(ExCommand::WindoDiffThis)
            } else {
                Err(ModalError::UnknownCommand(body.to_owned()))
            }
        }
        "h" | "help" => Ok(ExCommand::Help(opt_arg(rest))),
        "packages" => {
            no_args("packages", rest)?;
            Ok(ExCommand::Packages)
        }
        "colo" | "colorscheme" => parse_colorscheme_args(cmd, rest),
        "set" | "se" => {
            if rest.is_empty() {
                return Err(ModalError::InvalidCommandArgs(
                    ":set requires an option argument".to_owned(),
                ));
            }
            let op = parse_set_option(rest)?;
            Ok(ExCommand::SetOption(op))
        }
        _ => Err(ModalError::UnknownCommand(typed.to_owned())),
    }
}

fn parse_colorscheme_args(cmd: &str, rest: &str) -> Result<ExCommand, ModalError> {
    let mut parts = rest.split_whitespace();
    let Some(first) = parts.next() else {
        return Ok(ExCommand::ColorScheme {
            name: None,
            save: false,
        });
    };
    if first == "--save" {
        let Some(name) = parts.next() else {
            return Err(ModalError::InvalidCommandArgs(format!(
                ":{cmd} --save requires a theme name"
            )));
        };
        if parts.next().is_some() {
            return Err(ModalError::InvalidCommandArgs(format!(
                ":{cmd} takes [theme] or --save <theme>"
            )));
        }
        return Ok(ExCommand::ColorScheme {
            name: Some(name.to_owned()),
            save: true,
        });
    }
    if parts.next().is_some() {
        return Err(ModalError::InvalidCommandArgs(format!(
            ":{cmd} takes [theme] or --save <theme>"
        )));
    }
    Ok(ExCommand::ColorScheme {
        name: Some(first.to_owned()),
        save: false,
    })
}

/// Parses a `:set` argument (e.g. `nu`, `nonu`, `ic!`, `ts=4`, `inccommand=split`).
pub fn parse_set_option(arg: &str) -> Result<SetOptionOp, ModalError> {
    let trimmed = arg.trim();
    if trimmed.is_empty() {
        return Err(ModalError::InvalidCommandArgs(
            ":set requires an option argument".to_owned(),
        ));
    }

    if let Some((lhs, rhs)) = trimmed.split_once('=').or_else(|| trimmed.split_once(':')) {
        let key = lhs.trim();
        let val = rhs.trim();
        return match key {
            "inccommand" | "icm" => match val {
                "split" => Ok(SetOptionOp::IncCommand(IncCommandMode::Split)),
                "nosplit" | "" => Ok(SetOptionOp::IncCommand(IncCommandMode::NoSplit)),
                _ => Err(ModalError::InvalidCommandArgs(format!(
                    "E474: Invalid argument: inccommand={val}"
                ))),
            },
            "tabstop" | "ts" => parse_num_option(NumberOption::TabStop, key, val),
            "shiftwidth" | "sw" => parse_num_option(NumberOption::ShiftWidth, key, val),
            "scrolloff" | "so" => parse_num_option(NumberOption::ScrollOff, key, val),
            _ => Err(ModalError::UnknownCommand(format!("set {trimmed}"))),
        };
    }

    if let Some(base) = trimmed.strip_suffix('!') {
        let opt = parse_bool_option_name(base)
            .ok_or_else(|| ModalError::UnknownCommand(format!("set {trimmed}")))?;
        return Ok(SetOptionOp::Bool {
            option: opt,
            value: None,
        });
    }

    if let Some(base) = trimmed.strip_prefix("inv")
        && let Some(opt) = parse_bool_option_name(base)
    {
        return Ok(SetOptionOp::Bool {
            option: opt,
            value: None,
        });
    }

    if let Some(base) = trimmed.strip_prefix("no")
        && let Some(opt) = parse_bool_option_name(base)
    {
        return Ok(SetOptionOp::Bool {
            option: opt,
            value: Some(false),
        });
    }

    if let Some(opt) = parse_bool_option_name(trimmed) {
        return Ok(SetOptionOp::Bool {
            option: opt,
            value: Some(true),
        });
    }

    Err(ModalError::UnknownCommand(format!("set {trimmed}")))
}

fn parse_num_option(
    option: NumberOption,
    name: &str,
    val: &str,
) -> Result<SetOptionOp, ModalError> {
    let parsed = val.parse::<usize>().map_err(|_| {
        ModalError::InvalidCommandArgs(format!("E521: Number required after =: {name}={val}"))
    })?;
    Ok(SetOptionOp::Number {
        option,
        value: parsed,
    })
}

fn parse_bool_option_name(name: &str) -> Option<BoolOption> {
    match name {
        "wrap" => Some(BoolOption::Wrap),
        "number" | "nu" => Some(BoolOption::Number),
        "relativenumber" | "rnu" => Some(BoolOption::Relativenumber),
        "ignorecase" | "ic" => Some(BoolOption::IgnoreCase),
        "smartcase" | "scs" => Some(BoolOption::SmartCase),
        "hlsearch" | "hls" => Some(BoolOption::HlSearch),
        "wrapscan" | "ws" => Some(BoolOption::WrapScan),
        "list" => Some(BoolOption::List),
        "cursorline" | "cul" => Some(BoolOption::CursorLine),
        "scrollbind" | "scb" => Some(BoolOption::ScrollBind),
        "expandtab" | "et" => Some(BoolOption::ExpandTab),
        "confirm" | "cf" => Some(BoolOption::Confirm),
        "autoread" | "ar" => Some(BoolOption::AutoRead),
        _ => None,
    }
}

fn is_valid_sub_delimiter(ch: char) -> bool {
    !ch.is_alphanumeric() && !ch.is_whitespace() && !matches!(ch, '\\' | '|' | '&' | '"')
}

/// `text` after the command word `name`, typed in any case.
fn strip_command<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.get(..name.len())
        .filter(|head| head.eq_ignore_ascii_case(name))
        .map(|_| &text[name.len()..])
}

fn try_parse_substitute_command(body: &str) -> Option<Result<(ExCommand, &str), ModalError>> {
    let (range, after_range) = match parse_leading_range(body) {
        Ok(res) => res,
        Err(err) => return Some(Err(err)),
    };
    let args = substitute_args(after_range.trim_start())?;
    let typed = args.trim_start();
    if typed.starts_with(is_valid_sub_delimiter) {
        let parsed = parse_substitute_body(range, typed);
        return Some(parsed.map(|(spec, rest)| (ExCommand::Substitute(spec), rest)));
    }
    // Without a pattern it repeats the last one, with these flags.
    let parsed = line_commands::parse_repeat_flags(typed, false);
    Some(parsed.map(|(op, rest)| (ExCommand::Lines(Box::new(LineCommand { range, op })), rest)))
}

/// What follows `:s` or `:substitute`, when `text` is that command. Flags may
/// touch the short name (`:sg`), if no other command has the name.
fn substitute_args(text: &str) -> Option<&str> {
    let letters = text.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (word, after) = text.split_at(letters);
    if word.eq_ignore_ascii_case("s") || word.eq_ignore_ascii_case("substitute") {
        // `:s_x` and `:s1` are no substitutes.
        let glued = after.starts_with(|c: char| c.is_alphanumeric());
        return (!glued).then_some(after);
    }
    let flags = strip_command(word, "s")?;
    let only_flags = flags
        .chars()
        .all(|c| matches!(c, 'g' | 'c' | 'i' | 'I' | 'n'));
    let taken = EX_COMMAND_NAMES.contains(&&*canonical_ex_name(word));
    (only_flags && !taken).then(|| &text[1..])
}

/// Parses a complete `:substitute` command line (with or without leading `':'`).
pub fn parse_substitute(input: &str) -> Result<SubstituteSpec, ModalError> {
    let body = without_colons(input).trim_end();
    match try_parse_substitute_command(body) {
        Some(Ok((ExCommand::Substitute(spec), _))) => Ok(spec),
        Some(Err(err)) => Err(err),
        _ => Err(ModalError::UnknownCommand(body.to_owned())),
    }
}

/// Parses `/pattern/replacement/flags`: the command, and what follows a `|`
/// after the flags.
fn parse_substitute_body(
    range: Option<LineRange>,
    args: &str,
) -> Result<(SubstituteSpec, &str), ModalError> {
    let mut chars = args.chars();
    let delim = chars.next().unwrap_or('/');
    let (pattern, rest_after_pat, _) = scan_delimited_segment(chars.as_str(), delim);
    let (replacement, rest_after_repl, _) = scan_delimited_segment(rest_after_pat, delim);
    let (flags, rest) = rest_after_repl
        .split_once('|')
        .unwrap_or((rest_after_repl, ""));
    let spec = SubstituteSpec {
        range,
        pattern,
        replacement,
        flags: parse_substitute_flags(flags.trim())?,
    };
    Ok((spec, rest))
}

/// Scans until an unescaped `delim` (unescaping `\<delim>` to `<delim>`, preserving `\\`).
fn scan_delimited_segment(input: &str, delim: char) -> (String, &str, bool) {
    let mut out = String::new();
    let mut iter = input.char_indices().peekable();

    while let Some((idx, ch)) = iter.next() {
        if ch == '\\' {
            if let Some(&(_, next_ch)) = iter.peek() {
                iter.next();
                if next_ch == delim {
                    out.push(delim);
                } else {
                    out.push('\\');
                    out.push(next_ch);
                }
            } else {
                out.push('\\');
            }
        } else if ch == delim {
            let rest = &input[idx + ch.len_utf8()..];
            return (out, rest, true);
        } else {
            out.push(ch);
        }
    }

    (out, "", false)
}

fn parse_substitute_flags(flags_str: &str) -> Result<SubstituteFlags, ModalError> {
    let mut flags = SubstituteFlags::default();
    for ch in flags_str.chars() {
        match ch {
            'g' => flags.global = true,
            'i' => {
                flags.case_insensitive = true;
                flags.case_sensitive = false;
            }
            'I' => {
                flags.case_sensitive = true;
                flags.case_insensitive = false;
            }
            'c' => flags.confirm = true,
            'n' => flags.count_only = true,
            _ if ch.is_whitespace() => {}
            other => {
                return Err(ModalError::InvalidCommandArgs(format!(
                    "E488: Trailing characters / unknown :s flag '{other}'"
                )));
            }
        }
    }
    Ok(flags)
}

/// Translates Vim `:substitute` replacement syntax into Rust `regex` replacement syntax.
///
/// Supports `&` / `\0` -> `${0}`, `\1`..`\9` -> `${1}`..`${9}`, literal `$` -> `$$`,
/// `\&` -> `&`, `\\` -> `\`, `\n` / `\r` -> newline, and `\t` -> tab.
#[must_use]
pub fn translate_vim_replacement(tmpl: &str) -> String {
    let mut out = String::with_capacity(tmpl.len());
    let mut chars = tmpl.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '&' => out.push_str("${0}"),
            '$' => out.push_str("$$"),
            // Typed with `<C-v><CR>`: a new line, as `\r`.
            '\r' => out.push('\n'),
            '\\' => match chars.next() {
                Some('0') => out.push_str("${0}"),
                Some(d @ '1'..='9') => {
                    out.push_str("${");
                    out.push(d);
                    out.push('}');
                }
                Some('&') => out.push('&'),
                Some('$') => out.push_str("$$"),
                Some('\\') => out.push('\\'),
                Some('n' | 'r') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            },
            other => out.push(other),
        }
    }

    out
}

pub(crate) fn compile_substitute_regex(
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    base_opts: SearchOptions,
) -> Result<(String, Regex), ModalError> {
    let effective_pattern = if spec.pattern.is_empty() {
        last_search
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ModalError::PatternNotFound("no previous regular expression".to_owned())
            })?
            .to_owned()
    } else {
        spec.pattern.clone()
    };

    let mut eff_opts = base_opts;
    let mut force_ic_only = false;
    if spec.flags.case_insensitive {
        eff_opts.ignorecase = true;
        eff_opts.smartcase = false;
        force_ic_only = true;
    } else if spec.flags.case_sensitive {
        eff_opts.ignorecase = false;
        eff_opts.smartcase = false;
    }

    let regex = compile_search_regex(&effective_pattern, eff_opts, force_ic_only)?;
    Ok((effective_pattern, regex))
}

fn line_content_str_and_start(buf: &Buffer, row: usize) -> (usize, String) {
    let rope = buf.rope();
    let row_start_byte = rope.line_to_byte(row);
    let slice = rope.line(row);
    let mut len = slice.len_bytes();
    if len > 0 && slice.byte(len - 1) == b'\n' {
        len -= 1;
        if len > 0 && slice.byte(len - 1) == b'\r' {
            len -= 1;
        }
    }
    let text = rope
        .byte_slice(row_start_byte..row_start_byte + len)
        .to_string();
    (row_start_byte, text)
}

pub(crate) fn format_sub_summary(total_matches: usize, affected_lines: usize) -> String {
    let sub_word = if total_matches == 1 {
        "substitution"
    } else {
        "substitutions"
    };
    let line_word = if affected_lines == 1 { "line" } else { "lines" };
    format!("{total_matches} {sub_word} on {affected_lines} {line_word}")
}

fn first_non_blank_char_col(line_text: &str) -> usize {
    for (char_idx, ch) in line_text.chars().enumerate() {
        if ch != ' ' && ch != '\t' {
            return char_idx;
        }
    }
    0
}

fn compute_post_edit_line_cursor(buf: &Buffer, edits: &[Edit], target_row: usize) -> CharIdx {
    let mut working = buf.rope().clone();
    if let Ok(cs) = ChangeSet::from_edits(edits.to_vec(), &working) {
        let tx = Transaction::new(cs, None, None, None, TxOrigin::User);
        let _ = tx.apply(&mut working);
    }
    // A replacement with a line break moves the last line down.
    let added: usize = edits
        .iter()
        .map(|edit| edit.replacement.matches('\n').count())
        .sum();
    let clamped_row = (target_row + added).min(line_count(&working).saturating_sub(1));
    let row_start_byte = working.line_to_byte(clamped_row);
    let slice = working.line(clamped_row);
    let mut len = slice.len_bytes();
    if len > 0 && slice.byte(len - 1) == b'\n' {
        len -= 1;
        if len > 0 && slice.byte(len - 1) == b'\r' {
            len -= 1;
        }
    }
    let after_text = working
        .byte_slice(row_start_byte..row_start_byte + len)
        .to_string();
    let col = first_non_blank_char_col(&after_text);
    CharIdx(working.line_to_char(clamped_row) + col)
}

/// Executes `:substitute` on the active buffer of `editor`.
///
/// Non-confirm substitutions build a single [`ChangeSet`] and commit one
/// [`Transaction`] (`TxOrigin::User`) so a single `u` undoes the entire command.
pub fn execute_substitute(
    editor: &mut EditorState,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
) -> Result<SubstituteOutcome, ModalError> {
    let compiled = compile_substitute_regex(spec, last_search, opts)?;
    run_substitute(editor, spec, last_search, opts, &compiled)
}

/// [`execute_substitute`] with the pattern [`compile_substitute_regex`] gave.
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn run_substitute(
    editor: &mut EditorState,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
    (effective_pattern, regex): &(String, Regex),
) -> Result<SubstituteOutcome, ModalError> {
    let cursor_before = editor.cursor();
    let (cursor_row, _) = editor.cursor_row_byte_col();
    let rust_repl = translate_vim_replacement(&spec.replacement);

    let (start_row, end_row, edits, candidates, total_matches, affected_lines, last_affected_row) = {
        let buf = editor.active_buffer();
        let (start_row, end_row) =
            resolve_line_range(buf, spec.range.as_ref(), cursor_row.0, last_search, opts)?;

        let mut edits = Vec::new();
        let mut candidates = Vec::new();
        let mut total_matches = 0usize;
        let mut affected_lines = 0usize;
        let mut last_affected_row = start_row;

        for row in start_row..=end_row {
            let (row_start_byte, line_text) = line_content_str_and_start(buf, row);
            let mut line_matches = 0usize;

            if spec.flags.global {
                for caps in regex.captures_iter(&line_text) {
                    let Some(m) = caps.get(0) else {
                        continue;
                    };
                    let mut expanded = String::new();
                    caps.expand(&rust_repl, &mut expanded);
                    let abs_start = ByteIdx(row_start_byte + m.start());
                    let abs_end = ByteIdx(row_start_byte + m.end());
                    if spec.flags.confirm {
                        candidates.push(SubstituteCandidate {
                            row: BufferRow(row),
                            line_byte_start: m.start(),
                            line_byte_end: m.end(),
                            abs_start,
                            abs_end,
                            original: m.as_str().to_owned(),
                            replacement: expanded,
                        });
                    } else if !spec.flags.count_only {
                        edits.push(Edit::new(abs_start, abs_end, expanded));
                    }
                    line_matches += 1;
                }
            } else if let Some(caps) = regex.captures(&line_text)
                && let Some(m) = caps.get(0)
            {
                let mut expanded = String::new();
                caps.expand(&rust_repl, &mut expanded);
                let abs_start = ByteIdx(row_start_byte + m.start());
                let abs_end = ByteIdx(row_start_byte + m.end());
                if spec.flags.confirm {
                    candidates.push(SubstituteCandidate {
                        row: BufferRow(row),
                        line_byte_start: m.start(),
                        line_byte_end: m.end(),
                        abs_start,
                        abs_end,
                        original: m.as_str().to_owned(),
                        replacement: expanded,
                    });
                } else if !spec.flags.count_only {
                    edits.push(Edit::new(abs_start, abs_end, expanded));
                }
                line_matches += 1;
            }

            if line_matches > 0 {
                total_matches += line_matches;
                affected_lines += 1;
                last_affected_row = row;
            }
        }

        (
            start_row,
            end_row,
            edits,
            candidates,
            total_matches,
            affected_lines,
            last_affected_row,
        )
    };
    let _ = (start_row, end_row);

    if total_matches == 0 {
        return Err(ModalError::PatternNotFound(effective_pattern.clone()));
    }

    if spec.flags.count_only {
        let message = format!(
            "{total_matches} {} on {affected_lines} {}",
            if total_matches == 1 {
                "match"
            } else {
                "matches"
            },
            if affected_lines == 1 { "line" } else { "lines" }
        );
        return Ok(SubstituteOutcome::CountOnly {
            total_matches,
            affected_lines,
            message,
        });
    }

    if spec.flags.confirm {
        return Ok(SubstituteOutcome::NeedsConfirm(
            ConfirmSubstituteSession::new(candidates, cursor_before),
        ));
    }

    let post_cursor =
        compute_post_edit_line_cursor(editor.active_buffer(), &edits, last_affected_row);
    let cs = ChangeSet::from_edits(edits, editor.active_buffer().rope())?;
    let tx = Transaction::new(
        cs,
        Some(cursor_before),
        Some(post_cursor),
        None,
        TxOrigin::User,
    );
    editor.commit_active(tx)?;

    let message = format_sub_summary(total_matches, affected_lines);
    Ok(SubstituteOutcome::Applied {
        total_matches,
        affected_lines,
        message,
    })
}
