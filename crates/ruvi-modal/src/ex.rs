//! Ex command parsing, `:substitute` with `inccommand=split`, `:confirm`, and `:set` (`T2.4`).

use regex::Regex;
use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferRow, ByteIdx, CharIdx};
use ruvi_core::editor::{EditorState, SubstitutePreviewRow, SubstitutePreviewSnapshot};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};

use crate::actions::{
    BoolOption, ExCommand, IncCommandMode, ModalError, NumberOption, SetOptionOp,
};
use crate::scopes::{KeyCode, KeyPress};
use crate::search::{SearchOptions, compile_search_regex};

/// Single Ex line address (`12`, `.`, `$`, `'a`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineAddr {
    /// 1-based line number.
    Line(usize),
    /// Current cursor line (`.`).
    Current,
    /// Last line in buffer (`$`).
    Last,
    /// Buffer or visual mark (`'a`, `'<`, `'>`).
    Mark(char),
}

/// Ex line range specification (`%`, single line, or `start,end` span).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineRange {
    /// Entire buffer (`%`).
    WholeBuffer,
    /// Single line address (e.g. `:12` or `:.s/...`).
    Single(LineAddr),
    /// Inclusive line range (e.g. `:1,5` or `:'<,'>` or `:.,$`).
    Span(LineAddr, LineAddr),
}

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

/// Single line diff entry produced by [`compute_substitute_preview`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutePreviewLine {
    /// 0-based buffer row index.
    pub row: BufferRow,
    /// Original line text (excluding trailing line ending).
    pub before: String,
    /// Proposed line text after substitution.
    pub after: String,
}

/// Read-only live preview for `inccommand=split`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstitutePreview {
    /// Preview rows (capped at `max_preview_lines`).
    pub lines: Vec<SubstitutePreviewLine>,
    /// Total number of matches across the targeted range.
    pub total_matches: usize,
    /// Total number of lines affected across the targeted range.
    pub affected_lines: usize,
}

impl SubstitutePreview {
    /// Converts this preview into a [`SubstitutePreviewSnapshot`] for [`EditorState`].
    #[must_use]
    pub fn to_snapshot(&self) -> SubstitutePreviewSnapshot {
        SubstitutePreviewSnapshot {
            lines: self
                .lines
                .iter()
                .map(|line| SubstitutePreviewRow {
                    row: line.row,
                    before: line.before.clone(),
                    after: line.after.clone(),
                })
                .collect(),
            total_matches: self.total_matches,
            affected_lines: self.affected_lines,
        }
    }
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

    /// Returns the number of accepted replacements so far.
    #[must_use]
    pub fn accepted_count(&self) -> usize {
        self.accepted_indices.len()
    }

    /// Returns `true` when confirmation has finished.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        self.finished
    }

    /// Returns the statusline prompt shown for the active candidate.
    #[must_use]
    pub fn prompt_message(&self) -> String {
        match self.current_candidate() {
            Some(c) => format!(
                "replace with \"{}\" ({}/{})? (y/n/a/q/l)",
                c.replacement,
                self.current_idx + 1,
                self.candidates.len()
            ),
            None => String::new(),
        }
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

impl ConfirmPrompt {
    /// Creates a [`ConfirmPrompt`] for a dirty buffer and pending [`ExCommand`].
    #[must_use]
    pub fn for_dirty_command(pending: ExCommand, buffer_name: Option<&str>) -> Self {
        let label = buffer_name.unwrap_or("[No Name]");
        Self {
            message: format!("Save changes to \"{label}\"? [S]ave / [D]iscard / [C]ancel"),
            pending,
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

/// Parses an Ex command line (with or without leading `':'`) into an [`ExCommand`].
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub fn parse_ex_command(input: &str) -> Result<ExCommand, ModalError> {
    let trimmed = input.trim();
    let body = trimmed.strip_prefix(':').unwrap_or(trimmed).trim();
    if body.is_empty() {
        return Ok(ExCommand::NoOp);
    }

    // Try ranged or standalone `:substitute` first because delimiters attach directly to `s`.
    if let Some(sub_res) = try_parse_substitute_command(body) {
        return sub_res.map(ExCommand::Substitute);
    }

    let (cmd, rest) = match body.find(char::is_whitespace) {
        Some(idx) => (&body[..idx], body[idx..].trim()),
        None => (body, ""),
    };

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
        "w" | "write" => Ok(ExCommand::Write(opt_arg(rest))),
        "w!" | "write!" => Ok(ExCommand::ForceWrite(opt_arg(rest))),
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
        "LspRename" => {
            let name = rest.trim();
            if name.is_empty() {
                return Err(ModalError::InvalidCommandArgs(
                    ":LspRename requires a new name".to_owned(),
                ));
            }
            Ok(ExCommand::LspRename(name.to_owned()))
        }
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
        "e" | "edit" => Ok(ExCommand::Edit(opt_arg(rest))),
        "e!" | "edit!" => Ok(ExCommand::EditForce(opt_arg(rest))),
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
        "ls" | "buffers" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::BufList)
        }
        "sp" | "split" => Ok(ExCommand::Split(opt_arg(rest))),
        "vs" | "vsplit" => Ok(ExCommand::VSplit(opt_arg(rest))),
        "clo" | "close" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::Close)
        }
        "on" | "only" => {
            no_args(cmd, rest)?;
            Ok(ExCommand::Only)
        }
        "tabnew" | "tabe" | "tabedit" => Ok(ExCommand::TabNew(opt_arg(rest))),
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
            Ok(ExCommand::DiffSplit(rest.to_owned()))
        }
        "windo" => {
            if rest == "diffthis" {
                Ok(ExCommand::WindoDiffThis)
            } else {
                Err(ModalError::UnknownCommand(body.to_owned()))
            }
        }
        "h" | "help" => Ok(ExCommand::Help(opt_arg(rest))),
        "Agent" => Ok(ExCommand::Agent(rest.trim().to_owned())),
        "Packages" => {
            no_args("Packages", rest)?;
            Ok(ExCommand::Packages)
        }
        "set" | "se" => {
            if rest.is_empty() {
                return Err(ModalError::InvalidCommandArgs(
                    ":set requires an option argument".to_owned(),
                ));
            }
            let op = parse_set_option(rest)?;
            Ok(ExCommand::SetOption(op))
        }
        _ => Err(ModalError::UnknownCommand(cmd.to_owned())),
    }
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

/// Parses an optional leading [`LineRange`] prefix and returns `(range, remainder)`.
fn parse_leading_range(input: &str) -> Result<(Option<LineRange>, &str), ModalError> {
    let s = input.trim_start();
    if let Some(rest) = s.strip_prefix('%') {
        return Ok((Some(LineRange::WholeBuffer), rest));
    }

    let Some((first, after_first)) = parse_line_addr(s)? else {
        return Ok((None, s));
    };

    let after_first_trimmed = after_first.trim_start();
    if let Some(after_comma) = after_first_trimmed.strip_prefix(',') {
        let after_comma_trimmed = after_comma.trim_start();
        let (second, rest) = parse_line_addr(after_comma_trimmed)?.ok_or_else(|| {
            ModalError::InvalidCommandArgs(format!("invalid Ex range after comma: {input}"))
        })?;
        Ok((Some(LineRange::Span(first, second)), rest))
    } else {
        Ok((Some(LineRange::Single(first)), after_first))
    }
}

fn parse_line_addr(s: &str) -> Result<Option<(LineAddr, &str)>, ModalError> {
    if let Some(rest) = s.strip_prefix('.') {
        return Ok(Some((LineAddr::Current, rest)));
    }
    if let Some(rest) = s.strip_prefix('$') {
        return Ok(Some((LineAddr::Last, rest)));
    }
    if let Some(after_tick) = s.strip_prefix('\'') {
        let mut chars = after_tick.chars();
        let mark = chars.next().ok_or_else(|| {
            ModalError::InvalidCommandArgs("missing mark name after '".to_owned())
        })?;
        let rest = &after_tick[mark.len_utf8()..];
        return Ok(Some((LineAddr::Mark(mark), rest)));
    }

    let digit_bytes = s.bytes().take_while(u8::is_ascii_digit).count();
    if digit_bytes > 0 {
        let num = s[..digit_bytes].parse::<usize>().map_err(|_| {
            ModalError::InvalidCommandArgs(format!("line number overflow: {}", &s[..digit_bytes]))
        })?;
        return Ok(Some((LineAddr::Line(num), &s[digit_bytes..])));
    }

    Ok(None)
}

fn is_valid_sub_delimiter(ch: char) -> bool {
    !ch.is_alphanumeric() && !ch.is_whitespace() && ch != '\\'
}

fn try_parse_substitute_command(body: &str) -> Option<Result<SubstituteSpec, ModalError>> {
    let (range, after_range) = match parse_leading_range(body) {
        Ok(res) => res,
        Err(err) => return Some(Err(err)),
    };
    let rest = after_range.trim_start();

    let after_cmd = if let Some(tail) = rest.strip_prefix("substitute") {
        // Must not be part of a longer identifier.
        if tail.chars().next().is_some_and(char::is_alphanumeric) {
            return None;
        }
        tail
    } else {
        let tail = rest.strip_prefix('s')?;
        let next = tail.chars().next();
        match next {
            Some(ch) if is_valid_sub_delimiter(ch) => tail,
            Some(ch) if ch.is_whitespace() => {
                let trimmed_tail = tail.trim_start();
                if trimmed_tail
                    .chars()
                    .next()
                    .is_some_and(is_valid_sub_delimiter)
                    || (trimmed_tail.is_empty() && range.is_some())
                {
                    trimmed_tail
                } else {
                    return None;
                }
            }
            None if range.is_some() => "",
            _ => return None,
        }
    };

    Some(parse_substitute_body(range, after_cmd, false))
}

/// Parses a complete `:substitute` command line (with or without leading `':'`).
pub fn parse_substitute(input: &str) -> Result<SubstituteSpec, ModalError> {
    let body = input
        .trim()
        .strip_prefix(':')
        .unwrap_or(input.trim())
        .trim();
    match try_parse_substitute_command(body) {
        Some(res) => res,
        None => Err(ModalError::UnknownCommand(body.to_owned())),
    }
}

/// Parses an incomplete `:substitute` command line for `inccommand=split` live preview
/// (e.g. `:%s/foo/bar` without a closing `/`).
///
/// Returns `None` until at least the pattern delimiter and separator before replacement
/// are present (e.g. `%s/foo/` or `%s/foo/bar`).
#[must_use]
pub fn parse_live_substitute(cmdline: &str) -> Option<SubstituteSpec> {
    let body = cmdline.trim_start();
    let body = body.strip_prefix(':').unwrap_or(body).trim_start();
    let (range, after_range) = parse_leading_range(body).ok()?;
    let rest = after_range.trim_start();

    let after_cmd = if let Some(tail) = rest.strip_prefix("substitute") {
        if tail.chars().next().is_some_and(char::is_alphanumeric) {
            return None;
        }
        tail
    } else {
        let tail = rest.strip_prefix('s')?;
        let next = tail.chars().next()?;
        if is_valid_sub_delimiter(next) {
            tail
        } else if next.is_whitespace() {
            let trimmed_tail = tail.trim_start();
            if trimmed_tail
                .chars()
                .next()
                .is_some_and(is_valid_sub_delimiter)
            {
                trimmed_tail
            } else {
                return None;
            }
        } else {
            return None;
        }
    };

    parse_substitute_body(range, after_cmd, true).ok()
}

fn parse_substitute_body(
    range: Option<LineRange>,
    after_cmd: &str,
    allow_incomplete: bool,
) -> Result<SubstituteSpec, ModalError> {
    let trimmed = after_cmd.trim_start();
    let mut chars = trimmed.chars();
    let Some(delim) = chars.next() else {
        return if allow_incomplete {
            Err(ModalError::InvalidCommandArgs("incomplete".to_owned()))
        } else {
            Ok(SubstituteSpec {
                range,
                pattern: String::new(),
                replacement: String::new(),
                flags: SubstituteFlags::default(),
            })
        };
    };

    if !is_valid_sub_delimiter(delim) {
        return Err(ModalError::InvalidCommandArgs(format!(
            "invalid :substitute delimiter '{delim}'"
        )));
    }

    let (pattern, rest_after_pat, found_pat_delim) = scan_delimited_segment(chars.as_str(), delim);
    if !found_pat_delim {
        if allow_incomplete {
            return Err(ModalError::InvalidCommandArgs(
                "missing replacement delimiter in :substitute".to_owned(),
            ));
        }
        return Ok(SubstituteSpec {
            range,
            pattern,
            replacement: String::new(),
            flags: SubstituteFlags::default(),
        });
    }

    let (replacement, rest_after_repl, found_repl_delim) =
        scan_delimited_segment(rest_after_pat, delim);

    let flags = if found_repl_delim {
        parse_substitute_flags(rest_after_repl.trim())?
    } else {
        SubstituteFlags::default()
    };

    Ok(SubstituteSpec {
        range,
        pattern,
        replacement,
        flags,
    })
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

fn compile_substitute_regex(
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

fn resolve_line_addr(buf: &Buffer, addr: LineAddr, cursor_row: usize) -> Result<usize, ModalError> {
    let total_lines = buf.len_lines().max(1);
    let last_row = total_lines - 1;

    match addr {
        LineAddr::Line(n) => {
            if n == 0 || n > total_lines {
                return Err(ModalError::InvalidCommandArgs(format!(
                    "E16: Invalid range: line {n}"
                )));
            }
            Ok(n - 1)
        }
        LineAddr::Current => Ok(cursor_row.min(last_row)),
        LineAddr::Last => Ok(last_row),
        LineAddr::Mark(m) => buf
            .mark(m)
            .map(|pt| pt.row.0.min(last_row))
            .ok_or_else(|| ModalError::InvalidCommandArgs(format!("E20: Mark '{m}' not set"))),
    }
}

/// Resolves `range` against `buf` and `cursor_row` into inclusive 0-based `(start_row, end_row)`.
pub fn resolve_line_range(
    buf: &Buffer,
    range: Option<LineRange>,
    cursor_row: usize,
) -> Result<(usize, usize), ModalError> {
    let total_lines = buf.len_lines().max(1);
    let last_row = total_lines - 1;

    match range {
        None => {
            let r = cursor_row.min(last_row);
            Ok((r, r))
        }
        Some(LineRange::WholeBuffer) => Ok((0, last_row)),
        Some(LineRange::Single(addr)) => {
            let r = resolve_line_addr(buf, addr, cursor_row)?;
            Ok((r, r))
        }
        Some(LineRange::Span(a, b)) => {
            let ra = resolve_line_addr(buf, a, cursor_row)?;
            let rb = resolve_line_addr(buf, b, cursor_row)?;
            if ra > rb {
                return Err(ModalError::InvalidCommandArgs(
                    "E16: Invalid range: start > end".to_owned(),
                ));
            }
            Ok((ra, rb))
        }
    }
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

fn format_sub_summary(total_matches: usize, affected_lines: usize) -> String {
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
    let clamped_row = target_row.min(working.len_lines().saturating_sub(1));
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
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub fn execute_substitute(
    editor: &mut EditorState,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
) -> Result<SubstituteOutcome, ModalError> {
    let cursor_before = editor.cursor();
    let (cursor_row, _) = editor.cursor_row_byte_col();

    let (effective_pattern, regex) = compile_substitute_regex(spec, last_search, opts)?;
    let rust_repl = translate_vim_replacement(&spec.replacement);

    let (start_row, end_row, edits, candidates, total_matches, affected_lines, last_affected_row) = {
        let buf = editor.active_buffer();
        let (start_row, end_row) = resolve_line_range(buf, spec.range, cursor_row.0)?;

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
        return Err(ModalError::PatternNotFound(effective_pattern));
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

/// Computes a pure, read-only `inccommand=split` preview without mutating `buf`.
///
/// Uses row `0` when `spec.range` refers to the current line; callers with an active
/// cursor row should prefer [`compute_substitute_preview_at`].
#[must_use]
pub fn compute_substitute_preview(
    buf: &Buffer,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
    max_preview_lines: usize,
) -> Option<SubstitutePreview> {
    compute_substitute_preview_at(buf, 0, spec, last_search, opts, max_preview_lines)
}

/// Cursor-aware read-only `inccommand=split` preview calculation.
#[must_use]
pub fn compute_substitute_preview_at(
    buf: &Buffer,
    cursor_row: usize,
    spec: &SubstituteSpec,
    last_search: Option<&str>,
    opts: SearchOptions,
    max_preview_lines: usize,
) -> Option<SubstitutePreview> {
    let (_, regex) = compile_substitute_regex(spec, last_search, opts).ok()?;
    let (start_row, end_row) = resolve_line_range(buf, spec.range, cursor_row).ok()?;
    let rust_repl = translate_vim_replacement(&spec.replacement);

    let mut lines = Vec::new();
    let mut total_matches = 0usize;
    let mut affected_lines = 0usize;

    for row in start_row..=end_row {
        let (_, before) = line_content_str_and_start(buf, row);
        let mut after = String::new();
        let mut last_end = 0usize;
        let mut line_matches = 0usize;

        if spec.flags.global {
            for caps in regex.captures_iter(&before) {
                let Some(m) = caps.get(0) else {
                    continue;
                };
                after.push_str(&before[last_end..m.start()]);
                caps.expand(&rust_repl, &mut after);
                last_end = m.end();
                line_matches += 1;
            }
        } else if let Some(caps) = regex.captures(&before)
            && let Some(m) = caps.get(0)
        {
            after.push_str(&before[..m.start()]);
            caps.expand(&rust_repl, &mut after);
            last_end = m.end();
            line_matches += 1;
        }

        if line_matches > 0 {
            after.push_str(&before[last_end..]);
            total_matches += line_matches;
            affected_lines += 1;
            if lines.len() < max_preview_lines {
                lines.push(SubstitutePreviewLine {
                    row: BufferRow(row),
                    before,
                    after,
                });
            }
        }
    }

    if total_matches == 0 {
        return None;
    }

    Some(SubstitutePreview {
        lines,
        total_matches,
        affected_lines,
    })
}
