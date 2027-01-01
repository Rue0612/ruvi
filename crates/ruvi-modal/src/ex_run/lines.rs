//! The commands on a range of lines: `:d`, `:y`, `:m`, `:t`, `:>`, `:<`,
//! `:j`, `:pu`, `:r`, `:sort`, `:ret`, `:12`, and `:s` without a pattern.

use super::*;
use crate::ex::sort::SortSpec;
use crate::ex::{Addresses, LineCommand, LineOp, RepeatSubstitute, last_text_row};
use ruvi_core::file_lines::text_end_byte;

/// Rows a command works on, first and last.
pub(super) type Rows = (usize, usize);

fn register_or_unnamed(register: Option<RegisterName>) -> RegisterName {
    register.unwrap_or(RegisterName::Unnamed)
}

/// The text of `rows`, without the last newline.
pub(super) fn text_of((start, end): Rows, buf: &Buffer) -> String {
    let rope = buf.rope();
    let from = rope.line_to_char(start);
    let to = rope.line_to_char(end) + line_content_char_len(buf, end);
    rope.slice(from..to).to_string()
}

/// The edit that puts `text` above `row`, which may be one past the last.
pub(super) fn insert_lines(text: &str, row: usize, buf: &Buffer) -> Edit {
    let rope = buf.rope();
    if row < buf.len_lines() {
        let at = ByteIdx(rope.line_to_byte(row));
        Edit::new(at, at, format!("{text}\n"))
    } else {
        let at = ByteIdx(text_end_byte(rope).0);
        Edit::new(at, at, format!("\n{text}"))
    }
}

/// The edit that takes `rows` out.
pub(super) fn remove_lines((start, end): Rows, buf: &Buffer) -> Edit {
    let rope = buf.rope();
    let (from, to) = if end + 1 < buf.len_lines() {
        (rope.line_to_byte(start), rope.line_to_byte(end + 1))
    } else if start > 0 {
        let above = rope.line_to_char(start - 1) + line_content_char_len(buf, start - 1);
        (rope.char_to_byte(above), text_end_byte(rope).0)
    } else {
        (0, rope.len_bytes())
    };
    Edit::new(ByteIdx(from), ByteIdx(to), "")
}

/// The edit that puts `text` in the place of `rows`.
pub(super) fn replace_lines(text: &str, (start, end): Rows, buf: &Buffer) -> Edit {
    let rope = buf.rope();
    let to = rope.line_to_char(end) + line_content_char_len(buf, end);
    let (from, to) = (rope.line_to_byte(start), rope.char_to_byte(to));
    Edit::new(ByteIdx(from), ByteIdx(to), text)
}

pub(super) fn commit(edits: Vec<Edit>, editor: &mut EditorState) -> Result<(), ModalError> {
    let changes = ChangeSet::from_edits(edits, editor.active_buffer().rope())?;
    let cursor = editor.cursor();
    let tx = Transaction::new(changes, Some(cursor), Some(cursor), None, TxOrigin::User);
    editor.commit_active(tx)?;
    Ok(())
}

impl ModalEngine {
    /// Runs one [`LineCommand`].
    pub(crate) fn run_line_command(
        &mut self,
        command: LineCommand,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        self.as_one_change(editor, |engine, editor| engine.run_line_op(command, editor))
    }

    fn run_line_op(
        &mut self,
        LineCommand { range, op }: LineCommand,
        editor: &mut EditorState,
    ) -> Result<DispatchOutcome, ModalError> {
        let range = range.as_ref();
        match op {
            LineOp::GoTo => self.go_to_line(range, editor)?,
            LineOp::Delete(register, count) => {
                let rows = self.rows_with_count(range, count, editor)?;
                Self::delete_rows(rows, register, editor)?;
            }
            LineOp::Yank(register, count) => {
                let (start, end) = self.rows_with_count(range, count, editor)?;
                let lines = linewise_range(editor.active_buffer(), start, end);
                self.yank_resolved_range(editor, register, lines);
            }
            LineOp::Move(to) => {
                let rows = self.rows_and_folds(range, editor)?;
                let to = self.destination(&to, editor)?;
                self.move_rows(rows, to, editor)?;
            }
            LineOp::Copy(to) => {
                let (start, end) = self.rows_and_folds(range, editor)?;
                let to = self.destination(&to, editor)?;
                let want = self.column_to_keep(editor);
                let text = text_of((start, end), editor.active_buffer());
                commit(
                    vec![insert_lines(&text, to, editor.active_buffer())],
                    editor,
                )?;
                self.put_cursor(to + end - start, want, editor);
            }
            LineOp::Shift {
                right,
                levels,
                count,
            } => {
                let (start, end) = self.rows_with_count(range, count, editor)?;
                self.shift_lines(editor, start, end, right, levels)?;
                self.first_non_blank_of(end, editor);
            }
            LineOp::Join { keep_blanks, count } => {
                self.join_rows(range, count, keep_blanks, editor)?;
            }
            LineOp::Put { above, register } => self.put_lines(range, register, above, editor)?,
            LineOp::ReadFile(name) => self.read_file(range, name.as_deref(), editor)?,
            LineOp::Normal { keys, remap } => {
                let rows = match range {
                    Some(range) => Some(self.rows_of(Some(range), editor)?),
                    None => None,
                };
                return self.run_normal(rows, &keys, remap, editor);
            }
            LineOp::Sort(spec) => {
                let whole = LineRange::WholeBuffer;
                let rows = self.rows_and_folds(range.or(Some(&whole)), editor)?;
                self.sort_rows(rows, &spec, editor)?;
            }
            LineOp::Retab { spaces, tabstop } => {
                let whole = LineRange::WholeBuffer;
                let rows = self.rows_and_folds(range.or(Some(&whole)), editor)?;
                self.retab_rows(rows, spaces, tabstop, editor)?;
            }
            LineOp::Global {
                invert,
                pattern,
                command,
            } => return self.run_global(range, invert, &pattern, &command, editor),
            LineOp::Repeat(repeat) => {
                let spec = self.repeated_substitute(range, repeat)?;
                return self.execute_substitute_ex(spec, editor);
            }
        }
        Ok(DispatchOutcome::Continue)
    }

    fn addresses<'a>(&'a self, editor: &'a EditorState) -> Addresses<'a> {
        Addresses {
            buf: editor.active_buffer(),
            cursor_row: editor.cursor_row_byte_col().0.0,
            last_search: self.search_engine.last_pattern(),
            options: self.search_engine.options(),
        }
    }

    /// The rows of `range`. Two addresses take in the closed folds they touch.
    pub(super) fn rows_of(
        &self,
        range: Option<&LineRange>,
        editor: &EditorState,
    ) -> Result<Rows, ModalError> {
        match range {
            None | Some(LineRange::Single(_)) => self.addresses(editor).rows(range),
            _ => self.rows_and_folds(range, editor),
        }
    }

    /// The rows of `range`, with the whole of a closed fold at either end.
    /// `:g` works on lines, whatever is folded.
    pub(super) fn rows_and_folds(
        &self,
        range: Option<&LineRange>,
        editor: &EditorState,
    ) -> Result<Rows, ModalError> {
        let (start, end) = self.addresses(editor).rows(range)?;
        if self.ex_run.global.is_some() {
            return Ok((start, end));
        }
        let first = editor.closed_fold_at(start).map_or(start, |(top, _)| top);
        let last = editor.closed_fold_at(end).map_or(end, |(_, bottom)| bottom);
        Ok((first, last.min(last_text_row(editor.active_buffer()))))
    }

    /// `count` lines from the last one of `range`, or the range without one.
    fn rows_with_count(
        &self,
        range: Option<&LineRange>,
        count: Option<usize>,
        editor: &EditorState,
    ) -> Result<Rows, ModalError> {
        let (start, end) = self.rows_and_folds(range, editor)?;
        let Some(count) = count else {
            return Ok((start, end));
        };
        let last = last_text_row(editor.active_buffer());
        Ok((end, end.saturating_add(count - 1).min(last)))
    }

    /// The row that lines put after `addr` get; line 0 is above the first.
    fn destination(&self, addr: &LineAddr, editor: &EditorState) -> Result<usize, ModalError> {
        Self::checked_destination(self.addresses(editor).line(addr)?, editor)
    }

    fn checked_destination(line: isize, editor: &EditorState) -> Result<usize, ModalError> {
        usize::try_from(line)
            .ok()
            .filter(|&row| row <= last_text_row(editor.active_buffer()) + 1)
            .ok_or_else(|| ModalError::InvalidCommandArgs("E16: Invalid range".to_owned()))
    }

    /// The row below the last line of `range`, or below the cursor's.
    pub(super) fn row_below(
        &self,
        range: Option<&LineRange>,
        editor: &EditorState,
    ) -> Result<usize, ModalError> {
        let Some(range) = range else {
            return Ok(self.rows_and_folds(None, editor)?.1 + 1);
        };
        let last = self.addresses(editor).ends(range)?.1;
        Self::checked_destination(last, editor)
    }

    /// Puts the cursor in the screen column `want` of `row`.
    pub(super) fn put_cursor(&mut self, row: usize, want: usize, editor: &mut EditorState) {
        let row = row.min(last_text_row(editor.active_buffer()));
        let tabstop = editor.active_window().options.tabstop;
        let line = LineGraphemes::for_line(editor.active_buffer(), row);
        let grapheme = line
            .display_col_to_grapheme(want, tabstop)
            .min(line.max_normal_grapheme());
        set_cursor_row_char_col(editor, row, line.grapheme_to_char_col(grapheme, false));
        self.motion_state.curswant = Some(want);
    }

    pub(super) fn first_non_blank_of(&mut self, row: usize, editor: &mut EditorState) {
        let row = row.min(last_text_row(editor.active_buffer()));
        let line = LineGraphemes::for_line(editor.active_buffer(), row);
        let grapheme = line.first_non_blank_normal_grapheme();
        set_cursor_row_char_col(editor, row, line.grapheme_to_char_col(grapheme, false));
        self.motion_state.curswant = None;
    }

    fn go_to_line(
        &mut self,
        range: Option<&LineRange>,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let want = self.column_to_keep(editor);
        let addresses = self.addresses(editor);
        let line = match range {
            Some(range) => addresses.ends(range)?.1,
            None => return Ok(()),
        };
        self.put_cursor(usize::try_from(line - 1).unwrap_or(0), want, editor);
        Ok(())
    }

    fn delete_rows(
        (start, end): Rows,
        register: Option<RegisterName>,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let lines = linewise_range(editor.active_buffer(), start, end);
        Self::delete_resolved_range(editor, register, lines)?;
        let (row, _) = cursor_row_char_col(editor);
        let last = last_text_row(editor.active_buffer());
        if row > last {
            let line = LineGraphemes::for_line(editor.active_buffer(), last);
            let grapheme = line.first_non_blank_normal_grapheme();
            set_cursor_row_char_col(editor, last, line.grapheme_to_char_col(grapheme, false));
        }
        Ok(())
    }

    /// Moves `rows` above row `to`, and the marks on them with them.
    fn move_rows(
        &mut self,
        (start, end): Rows,
        to: usize,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        if to > start && to <= end {
            return Err(ModalError::InvalidCommandArgs(
                "E134: Cannot move a range of lines into itself".to_owned(),
            ));
        }
        let want = self.column_to_keep(editor);
        if to == start || to == end + 1 {
            self.put_cursor(end, want, editor);
            return Ok(());
        }
        let buf = editor.active_buffer();
        let insert = insert_lines(&text_of((start, end), buf), to, buf);
        let remove = remove_lines((start, end), buf);
        let up = to < start;
        let new_start = if up { to } else { to - (end - start + 1) };
        let marks: Vec<_> = buf
            .local_mark_points()
            .filter(|(_, point)| (start..=end).contains(&point.row.0))
            .collect();
        let edits = if up {
            vec![insert, remove]
        } else {
            vec![remove, insert]
        };
        commit(edits, editor)?;
        let id = editor.active_buffer_id();
        if let Some(buf) = editor.buffer_mut(id) {
            for (name, mut point) in marks {
                point.row.0 = point.row.0 - start + new_start;
                buf.set_mark(name, point);
            }
        }
        self.put_cursor(new_start + end - start, want, editor);
        Ok(())
    }

    fn join_rows(
        &mut self,
        range: Option<&LineRange>,
        count: Option<usize>,
        keep_blanks: bool,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let (start, mut end) = self.rows_with_count(range, count, editor)?;
        // One address joins that line with the next; two name them all.
        if start == end && matches!(range, None | Some(LineRange::Single(_))) {
            end = (end + 1).min(last_text_row(editor.active_buffer()));
        }
        set_cursor_row_char_col(editor, start, 0);
        if end > start {
            let dot = self.last_change.clone();
            self.execute_join_lines(editor, end - start + 1, keep_blanks)?;
            self.last_change = dot;
        }
        self.first_non_blank_of(start, editor);
        Ok(())
    }

    fn put_lines(
        &mut self,
        range: Option<&LineRange>,
        register: Option<RegisterName>,
        above: bool,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let name = register_or_unnamed(register);
        let entry = editor
            .read_register_with(
                name,
                self.last_search.as_deref(),
                self.last_ex.as_deref(),
                self.last_inserted.as_deref(),
            )
            .filter(|entry| !entry.text.is_empty())
            .ok_or_else(|| {
                let name = pending_cmd::register_char(name);
                ModalError::InvalidCommandArgs(format!("E353: Nothing in register {name}"))
            })?;
        let line = match range {
            Some(range) => self.addresses(editor).ends(range)?.1,
            None => self.rows_of(None, editor)?.1.cast_signed() + 1,
        };
        let row = usize::try_from(line)
            .ok()
            .filter(|&line| line <= last_text_row(editor.active_buffer()) + 1)
            .ok_or_else(|| ModalError::InvalidCommandArgs("E16: Invalid range".to_owned()))?;
        let row = if above { row.saturating_sub(1) } else { row };
        // Whatever was yanked goes in as whole lines.
        let text = entry.text.strip_suffix('\n').unwrap_or(&entry.text);
        let added = text.split('\n').count();
        commit(
            vec![insert_lines(text, row, editor.active_buffer())],
            editor,
        )?;
        self.first_non_blank_of(row + added - 1, editor);
        Ok(())
    }

    fn sort_rows(
        &mut self,
        rows: Rows,
        spec: &SortSpec,
        editor: &mut EditorState,
    ) -> Result<(), ModalError> {
        let pattern = match &spec.pattern {
            Some(typed) => {
                let addresses = self.addresses(editor);
                let pattern = addresses.pattern_or_last(typed)?;
                Some(compile_search_regex(pattern, addresses.options, false)?)
            }
            None => None,
        };
        let buf = editor.active_buffer();
        let before = text_of(rows, buf);
        let lines = before.split('\n').map(str::to_owned).collect();
        let after = spec.sort(lines, pattern.as_ref()).join("\n");
        if after != before {
            let from = buf.rope().line_to_byte(rows.0);
            let edit = Edit::new(ByteIdx(from), ByteIdx(from + before.len()), after);
            commit(vec![edit], editor)?;
        }
        self.first_non_blank_of(rows.0, editor);
        Ok(())
    }

    /// The last `:s` as `repeat` asks for it, on `range`.
    fn repeated_substitute(
        &self,
        range: Option<&LineRange>,
        repeat: RepeatSubstitute,
    ) -> Result<SubstituteSpec, ModalError> {
        let mut spec = self.ex_run.last_substitute.clone().ok_or_else(|| {
            ModalError::InvalidCommandArgs(
                "E33: No previous substitute regular expression".to_owned(),
            )
        })?;
        spec.range = range.cloned();
        if repeat.last_search {
            spec.pattern.clear();
        }
        let kept = if repeat.keep_flags {
            spec.flags
        } else {
            SubstituteFlags::default()
        };
        let typed = repeat.flags;
        spec.flags = SubstituteFlags {
            global: kept.global || typed.global,
            case_insensitive: typed.case_insensitive
                || (kept.case_insensitive && !typed.case_sensitive),
            case_sensitive: typed.case_sensitive
                || (kept.case_sensitive && !typed.case_insensitive),
            confirm: kept.confirm || typed.confirm,
            count_only: kept.count_only || typed.count_only,
        };
        Ok(spec)
    }
}
