//! `:g/pattern/command` and `:v/pattern/command`.

use super::marked_rows::MarkedRows;
use super::*;
use crate::ex::{compile_substitute_regex, run_substitute};

/// How many `:s` of one `:g` keep their pattern compiled.
const MOST_COMPILED: usize = 8;

fn row_matches(row: usize, regex: &Regex, buf: &Buffer) -> bool {
    let rope = buf.rope();
    let start = rope.line_to_char(row);
    let line = rope.slice(start..start + line_content_char_len(buf, row));
    // Most lines are in one piece: no copy.
    match line.as_str() {
        Some(text) => regex.is_match(text),
        None => regex.is_match(&line.to_string()),
    }
}

impl ModalEngine {
    pub(super) fn run_global(
        &mut self,
        range: Option<&LineRange>,
        invert: bool,
        pattern: &str,
        command: &str,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let last = self.search_engine.last_pattern().unwrap_or_default();
        let pattern = if pattern.is_empty() { last } else { pattern }.to_owned();
        if pattern.is_empty() {
            return Err(ModalError::PatternNotFound(
                "no previous regular expression".to_owned(),
            ));
        }
        let regex = compile_search_regex(&pattern, self.search_engine.options(), false)?;
        if self.ex_run.global.is_some() {
            return self.run_nested_global(range, invert, &regex, command, editor);
        }
        let whole = LineRange::WholeBuffer;
        let (start, end) = self.rows_and_folds(range.or(Some(&whole)), editor)?;
        self.search_engine
            .set_last_pattern(pattern.clone(), SearchDirection::Forward);
        self.last_search = Some(pattern.clone());

        let mut rows = Vec::new();
        for row in start..=end {
            self.ex_run.check_interrupt()?;
            if row_matches(row, &regex, editor.active_buffer()) != invert {
                rows.push(row);
            }
        }
        if rows.is_empty() {
            self.status_message.show(if invert {
                format!("Pattern found in every line: {pattern}")
            } else {
                format!("Pattern not found: {pattern}")
            });
            return Ok(DispatchOutcome::Continue);
        }

        editor.record_jump();
        self.ex_run.global = Some(GlobalRun::default());
        let holds = editor.hold_layout();
        let result = self.visit_rows(MarkedRows::new(rows), command, editor);
        if holds {
            editor.release_layout();
        }
        let run = self.ex_run.global.take().unwrap_or_default();
        if run.substituted.0 > 0 && result.is_ok() {
            let (matches, lines) = run.substituted;
            self.status_message
                .show(ex::format_sub_summary(matches, lines));
        }
        self.sync_search_highlights(editor, None);
        result
    }

    /// `:g/a/g/b/d`: the inner one only looks at the line of the outer one.
    fn run_nested_global(
        &mut self,
        range: Option<&LineRange>,
        invert: bool,
        regex: &Regex,
        command: &str,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        if range.is_some() {
            return Err(ModalError::InvalidCommandArgs(
                "E147: Cannot do :global recursive with a range".to_owned(),
            ));
        }
        let row = editor.cursor_row_byte_col().0.0;
        if row_matches(row, regex, editor.active_buffer()) == invert {
            return Ok(DispatchOutcome::Continue);
        }
        self.run_ex_text(command, Typed::default(), editor)
    }

    /// Runs `command` on each row. An error on one doesn't keep it from the
    /// others, as in Neovim: the first is told at the end.
    fn visit_rows(
        &mut self,
        mut rows: MarkedRows,
        command: &str,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let id = editor.active_buffer_id();
        let mut failed = None;
        // As in Neovim, each row starts at its first column, but the column
        // to go back to stays the one from before `:g`.
        let want = self.column_to_keep(editor);
        // What this command line changed before `:g`.
        let _ = editor.buffer_mut(id).map(Buffer::take_undo_block_edits);
        while let Some(row) = rows.next() {
            self.ex_run.check_interrupt()?;
            set_cursor_row_char_col(editor, row, 0);
            self.motion_state.curswant = Some(want);
            match self.run_ex_text(command, Typed::default(), editor) {
                Ok(outcome) if leaves(&outcome) => return Ok(outcome),
                // The answer to a question comes after this command.
                Ok(_) if self.asks_something() => return Ok(DispatchOutcome::Continue),
                Ok(outcome) => text_only(&outcome)?,
                Err(err @ (ModalError::Interrupted | ModalError::UnknownCommand(_))) => {
                    return Err(err);
                }
                Err(err) => {
                    failed.get_or_insert(err);
                }
            }
            if editor.active_buffer_id() != id {
                return Err(ModalError::InvalidCommandArgs(
                    ":g stopped: its command went to another file".to_owned(),
                ));
            }
            let edits = editor
                .buffer_mut(id)
                .map(Buffer::take_undo_block_edits)
                .unwrap_or_default();
            for edit in &edits {
                rows.follow(edit);
            }
        }
        failed.map_or(Ok(DispatchOutcome::Continue), Err)
    }

    pub(crate) const fn substitutes_in_global(&self) -> bool {
        self.ex_run.global.is_some()
    }

    /// Keeps `spec` for the next search and the next `:s` without a pattern.
    pub(crate) fn remember_substitute(&mut self, mut spec: SubstituteSpec) {
        if spec.pattern.is_empty() {
            let last = self.search_engine.last_pattern().unwrap_or_default();
            last.clone_into(&mut spec.pattern);
        } else {
            self.search_engine
                .set_last_pattern(spec.pattern.clone(), SearchDirection::Forward);
            self.last_search = Some(spec.pattern.clone());
        }
        if !spec.pattern.is_empty() {
            self.ex_run.last_substitute = Some(spec);
        }
    }

    /// A `:s` on one line of a `:g`: the pattern is compiled once, a line
    /// without a match is no error, and the count is told at the end.
    pub(crate) fn substitute_in_global(
        &mut self,
        spec: &SubstituteSpec,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        if spec.flags.confirm {
            return Err(ModalError::InvalidCommandArgs(
                "The c flag of :s doesn't work inside :g".to_owned(),
            ));
        }
        let last = self.search_engine.last_pattern();
        let options = self.search_engine.options();
        let Some(run) = &mut self.ex_run.global else {
            return Ok(());
        };
        let pattern = if spec.pattern.is_empty() {
            last.unwrap_or_default()
        } else {
            &spec.pattern
        };
        let known = run
            .compiled
            .iter()
            .position(|known| known.pattern == pattern && known.flags == spec.flags);
        let known = if let Some(known) = known {
            known
        } else {
            let regex = compile_substitute_regex(spec, last, options)?;
            let compiled = Compiled {
                pattern: pattern.to_owned(),
                flags: spec.flags,
                regex,
            };
            run.compiled.truncate(MOST_COMPILED - 1);
            run.compiled.insert(0, compiled);
            0
        };
        match run_substitute(editor, spec, last, options, &run.compiled[known].regex) {
            Ok(
                SubstituteOutcome::Applied {
                    total_matches,
                    affected_lines,
                    ..
                }
                | SubstituteOutcome::CountOnly {
                    total_matches,
                    affected_lines,
                    ..
                },
            ) => {
                run.substituted.0 += total_matches;
                run.substituted.1 += affected_lines;
                Ok(())
            }
            Ok(SubstituteOutcome::NeedsConfirm(_)) | Err(ModalError::PatternNotFound(_)) => Ok(()),
            Err(err) => Err(err),
        }
    }
}
