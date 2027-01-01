//! Operators that rewrite text in place: `gu`, `gU`, `g~`, `g?` and `gc`, and
//! `!`, which asks for the program that does.
//! The operators of Vim that Ruvi doesn't have end here too, so that they
//! take their motion and say so, instead of leaving the motion's keys to run.

use super::*;
use crate::comments::{comment_block, comment_style};
use crate::numbers::add_to_number;

/// What an operator writes over one stretch of text.
type Rewrite<'a> = dyn Fn(&str, usize) -> Option<String> + 'a;

/// Byte ranges of the buffer, one or more per row, in order.
type Spans = Vec<(usize, usize)>;

impl OperatorKind {
    /// `true` for the operators that [`ModalEngine::apply_text_operator`] runs.
    pub(crate) const fn rewrites_text(&self) -> bool {
        matches!(
            self,
            Self::Case(_) | Self::Comment | Self::Filter | Self::Missing(_)
        )
    }
}

impl ModalEngine {
    /// Runs a text operator over a motion, a text object or whole lines.
    pub(crate) fn apply_text_operator(
        &mut self,
        editor: &mut EditorState,
        op: &OperatorKind,
        count: usize,
        target: OperatorTarget,
        range: ResolvedRange,
    ) -> Result<(), ModalError> {
        if *op == OperatorKind::Filter {
            return self.ask_program_for(editor, &target, count, range);
        }
        let (row, col) = operator_cursor(editor, &target, count, range);
        if !self.rewrite_range(editor, op, range)? {
            return Ok(());
        }
        set_cursor_row_char_col(editor, row, col);
        clamp_cursor_to_normal_grapheme(editor);
        self.motion_state.curswant = Some(current_display_col(editor));
        if !self.replaying_dot {
            self.last_change = Some(RepeatableEdit::NormalOperator {
                op: op.clone(),
                register: None,
                count,
                target,
            });
        }
        Ok(())
    }

    /// Runs a text operator over the Visual selection.
    pub(crate) fn apply_visual_text_operator(
        &mut self,
        editor: &mut EditorState,
        op: OperatorKind,
    ) -> Result<(), ModalError> {
        if let OperatorKind::Case(change) = op {
            let rewrite = move |text: &str, _| Some(change.apply(text));
            return self.rewrite_selection(editor, &rewrite, VisualRepeatOp::Text(op));
        }
        let Some((vis, cur)) = self.take_visual_selection(editor, Mode::Normal) else {
            return Ok(());
        };
        let range = visual_linear_range(editor.active_buffer(), vis.kind, vis.anchor, cur);
        if op == OperatorKind::Filter {
            let start = match vis.kind {
                VisualKind::Line => range.start,
                _ => vis.anchor.min(cur),
            };
            return self.ask_program_for_selection(editor, start);
        }
        let start = vis.anchor.min(cur);
        if self.rewrite_range(editor, &op, range)? {
            let col = match vis.kind {
                VisualKind::Line => 0,
                _ => char_idx_to_row_char_col(editor.active_buffer(), start).1,
            };
            set_cursor_row_char_col(editor, range.start_row, col);
            clamp_cursor_to_normal_grapheme(editor);
            self.remember_visual_edit(
                vis.kind,
                range.end_row - range.start_row,
                range.end.0.saturating_sub(range.start.0),
                VisualRepeatOp::Text(op),
            );
        }
        Ok(())
    }

    /// `<C-a>` / `<C-x>` on the selection: the first number of each line. With
    /// `progressive`, each line adds `amount` once more than the one above.
    pub(crate) fn add_to_selected_numbers(
        &mut self,
        editor: &mut EditorState,
        amount: i64,
        progressive: bool,
    ) -> Result<(), ModalError> {
        let rewrite = move |text: &str, changed: usize| {
            let steps = if progressive { changed + 1 } else { 1 };
            let amount = amount.saturating_mul(i64::try_from(steps).unwrap_or(i64::MAX));
            let edit = add_to_number(text, 0, amount)?;
            Some(format!(
                "{}{}{}",
                &text[..edit.start],
                edit.new,
                &text[edit.end..]
            ))
        };
        let op = VisualRepeatOp::AddToNumber {
            amount,
            progressive,
        };
        self.rewrite_selection(editor, &rewrite, op)
    }

    /// Rewrites the selected part of every line and leaves Visual mode.
    fn rewrite_selection(
        &mut self,
        editor: &mut EditorState,
        rewrite: &Rewrite<'_>,
        op: VisualRepeatOp,
    ) -> Result<(), ModalError> {
        let Some((vis, cur)) = self.take_visual_selection(editor, Mode::Normal) else {
            return Ok(());
        };
        let buf = editor.active_buffer();
        let (spans, start, row_span, col_span) = if vis.kind == VisualKind::Block {
            let tabstop = editor.active_window().options.tabstop;
            let geom = compute_block_geometry(buf, vis.anchor, cur, vis.block_want_eol, tabstop);
            let first = LineGraphemes::for_line(buf, geom.min_row);
            let g = first.display_col_to_grapheme(geom.min_dcol, tabstop);
            let start =
                buf.rope().line_to_char(geom.min_row) + first.grapheme_to_char_col(g, false);
            let spans = block_spans(buf, &geom, tabstop);
            let cols = geom.max_dcol.saturating_sub(geom.min_dcol) + 1;
            (spans, CharIdx(start), geom.max_row - geom.min_row, cols)
        } else {
            let range = visual_linear_range(buf, vis.kind, vis.anchor, cur);
            let cols = range.end.0.saturating_sub(range.start.0);
            let rows = range.end_row - range.start_row;
            (row_spans(buf, range), range.start, rows, cols)
        };
        rewrite_spans(editor, &spans, rewrite)?;
        editor.set_cursor(start);
        clamp_cursor_to_normal_grapheme(editor);
        self.motion_state.curswant = Some(current_display_col(editor));
        self.remember_visual_edit(vis.kind, row_span, col_span, op);
        Ok(())
    }

    fn remember_visual_edit(
        &mut self,
        kind: VisualKind,
        row_span: usize,
        col_span: usize,
        op: VisualRepeatOp,
    ) {
        if !self.replaying_dot {
            self.last_change = Some(RepeatableEdit::VisualEdit {
                kind,
                row_span,
                col_span,
                op,
            });
        }
    }

    /// Changes the text of `range`. `false` when the operator could not run;
    /// the message then says why.
    fn rewrite_range(
        &mut self,
        editor: &mut EditorState,
        op: &OperatorKind,
        range: ResolvedRange,
    ) -> Result<bool, ModalError> {
        match op {
            OperatorKind::Case(change) => {
                let spans = row_spans(editor.active_buffer(), range);
                rewrite_spans(editor, &spans, &|text, _| Some(change.apply(text)))?;
                Ok(true)
            }
            OperatorKind::Comment => self.toggle_comments(editor, range.start_row, range.end_row),
            other => {
                self.status_message
                    .show(format!("Ruvi doesn't have {} yet", other.notation()));
                Ok(false)
            }
        }
    }

    fn toggle_comments(
        &mut self,
        editor: &mut EditorState,
        first: usize,
        last: usize,
    ) -> Result<bool, ModalError> {
        let buf = editor.active_buffer();
        let filetype = editor.active_filetype();
        let Some(style) = filetype.as_deref().and_then(comment_style) else {
            self.status_message
                .show("Ruvi doesn't know how this kind of file writes comments".to_owned());
            return Ok(false);
        };
        let lines: Vec<String> = (first..=last).map(|row| line_text(buf, row)).collect();
        let toggled = style.toggle(&lines);
        let spans = row_spans(buf, linewise_range(buf, first, last));
        let mut toggled = toggled.into_iter();
        let edits = spans.iter().zip(toggled.by_ref()).zip(&lines);
        let edits: Vec<Edit> = edits
            .filter(|((_, new), old)| new != *old)
            .map(|((&(start, end), new), _)| Edit::new(ByteIdx(start), ByteIdx(end), new))
            .collect();
        commit_edits(editor, edits)?;
        Ok(true)
    }

    /// The lines of the comment block around the cursor (`dgc`, `gcgc`).
    pub(crate) fn comment_lines_range(editor: &EditorState) -> Option<ResolvedRange> {
        let buf = editor.active_buffer();
        let style = comment_style(&editor.active_filetype()?)?;
        let (row, _) = cursor_row_char_col(editor);
        let line = |row| line_text(buf, row);
        let (first, last) = comment_block(style, row, buf.len_lines(), line)?;
        Some(linewise_range(buf, first, last))
    }
}

/// Where Neovim leaves the cursor: at the start of what the operator took. The
/// keys that take whole lines go through the first character of the line.
pub(crate) fn operator_cursor(
    editor: &EditorState,
    target: &OperatorTarget,
    count: usize,
    range: ResolvedRange,
) -> (usize, usize) {
    let buf = editor.active_buffer();
    if range.shape == RangeShape::Charwise {
        return char_idx_to_row_char_col(buf, range.start);
    }
    let (_, col) = cursor_row_char_col(editor);
    let first_char = leading_indent_string(buf, range.start_row).chars().count();
    let col = match target {
        OperatorTarget::Linewise if count > 1 => col,
        OperatorTarget::Linewise => col.min(first_char),
        OperatorTarget::Motion { .. } => col,
        _ => 0,
    };
    (range.start_row, col)
}

pub(crate) fn line_text(buf: &Buffer, row: usize) -> String {
    let len = line_content_char_len(buf, row);
    buf.rope().line(row).chars().take(len).collect()
}

/// `range` cut into rows, without the line ends.
fn row_spans(buf: &Buffer, range: ResolvedRange) -> Spans {
    let rope = buf.rope();
    (range.start_row..=range.end_row)
        .filter_map(|row| {
            let line = rope.line_to_char(row);
            let start = range.start.0.max(line);
            let end = range.end.0.min(line + line_content_char_len(buf, row));
            (start <= end).then(|| (rope.char_to_byte(start), rope.char_to_byte(end)))
        })
        .collect()
}

fn block_spans(buf: &Buffer, geom: &BlockGeometry, tabstop: u8) -> Spans {
    (geom.min_row..=geom.max_row)
        .filter_map(|row| {
            let line = LineGraphemes::for_line(buf, row);
            let (start, end) = block_row_byte_span(&line, geom.min_dcol, geom.max_dcol, tabstop)?;
            let at = buf.rope().line_to_byte(row);
            Some((at + start, at + end))
        })
        .collect()
}

/// `rewrite` gets each span's text and how many spans it changed before.
fn rewrite_spans(
    editor: &mut EditorState,
    spans: &[(usize, usize)],
    rewrite: &Rewrite<'_>,
) -> Result<(), ModalError> {
    let rope = editor.active_buffer().rope();
    let mut edits = Vec::new();
    for &(start, end) in spans {
        let old = rope.byte_slice(start..end).to_string();
        if let Some(new) = rewrite(&old, edits.len())
            && new != old
        {
            edits.push(Edit::new(ByteIdx(start), ByteIdx(end), new));
        }
    }
    commit_edits(editor, edits)
}

/// Commits `edits` as one undo step, or nothing without edits.
pub(crate) fn commit_edits(editor: &mut EditorState, edits: Vec<Edit>) -> Result<(), ModalError> {
    if edits.is_empty() {
        return Ok(());
    }
    let cursor = editor.cursor();
    let changes = ChangeSet::from_edits(edits, editor.active_buffer().rope())?;
    let tx = Transaction::new(changes, Some(cursor), Some(cursor), None, TxOrigin::User);
    editor.commit_active(tx)?;
    Ok(())
}
