//! Vim motions, display-line navigation, text objects, and grapheme helpers.

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{CharIdx, DisplayCol, VisualRow};
use ruvi_core::display_map::{
    char_display_width as core_char_display_width, grapheme_display_width,
};
use ruvi_core::editor::EditorState;
use unicode_segmentation::UnicodeSegmentation;

use crate::actions::{
    FindCharKind, MotionKind, OperatorKind, TextObjectKind, TextObjectSpec, VisualKind,
};
use crate::ai::{self, AiFind, AiPos, AiRegion, AiSearch};

/// Shape of a resolved motion or text object range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RangeShape {
    Charwise,
    Linewise,
}

/// Resolved buffer range produced by a motion or text object for an operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedRange {
    pub start: CharIdx,
    pub end: CharIdx,
    pub start_row: usize,
    pub end_row: usize,
    pub shape: RangeShape,
}

/// Most recent `f`/`F`/`t`/`T` character search for `;` and `,` repetition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LastFindChar {
    pub kind: FindCharKind,
    pub ch: char,
}

/// Persistent cursor column preferences across motions.
#[derive(Clone, Debug, Default)]
pub(crate) struct MotionState {
    pub curswant: Option<usize>,
    pub visual_curswant: Option<usize>,
    pub last_find: Option<LastFindChar>,
    /// `mini.ai` search range in lines (`n_lines`); `None` keeps Vim textobjects.
    pub ai_n_lines: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CharClass {
    Whitespace,
    Keyword,
    Punctuation,
}

pub(crate) const fn is_vim_blank(ch: char) -> bool {
    ch == ' ' || ch == '\t'
}

pub(crate) fn char_class(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Keyword
    } else {
        CharClass::Punctuation
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GraphemeSpan {
    pub byte_start: usize,
    pub byte_end: usize,
    pub char_start: usize,
    pub char_end: usize,
    pub class: CharClass,
    pub is_blank: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LineGraphemes {
    pub spans: Vec<GraphemeSpan>,
    pub total_chars: usize,
    pub line_text: String,
}

impl LineGraphemes {
    pub(crate) fn for_line(buf: &Buffer, row: usize) -> Self {
        let mut out = Self::default();
        out.populate_from(buf, row);
        out
    }

    pub(crate) fn populate_from(&mut self, buf: &Buffer, row: usize) {
        self.spans.clear();
        self.total_chars = 0;
        self.line_text.clear();

        let content_chars = line_content_char_len(buf, row);
        if content_chars == 0 || row >= buf.len_lines() {
            return;
        }

        self.line_text.reserve(content_chars);
        self.line_text
            .extend(buf.rope().line(row).chars().take(content_chars));

        let mut char_acc = 0usize;
        for (byte_start, g) in self.line_text.grapheme_indices(true) {
            let g_chars = g.chars().count();
            let first = g.chars().next().unwrap_or(' ');
            let byte_end = byte_start + g.len();
            let char_start = char_acc;
            let char_end = char_acc + g_chars;
            self.spans.push(GraphemeSpan {
                byte_start,
                byte_end,
                char_start,
                char_end,
                class: char_class(first),
                is_blank: g_chars == 1 && is_vim_blank(first),
            });
            char_acc = char_end;
        }
        self.total_chars = char_acc;
    }

    pub(crate) fn len(&self) -> usize {
        self.spans.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    pub(crate) fn max_normal_grapheme(&self) -> usize {
        self.spans.len().saturating_sub(1)
    }

    pub(crate) fn class_at(&self, g_idx: usize) -> CharClass {
        self.spans[g_idx].class
    }

    pub(crate) fn grapheme_str(&self, g_idx: usize) -> &str {
        let span = self.spans[g_idx];
        &self.line_text[span.byte_start..span.byte_end]
    }

    pub(crate) fn grapheme_byte_range(&self, g_idx: usize) -> (usize, usize) {
        let span = self.spans[g_idx];
        (span.byte_start, span.byte_end)
    }

    pub(crate) fn grapheme_char_start(&self, g_idx: usize) -> usize {
        self.spans[g_idx].char_start
    }

    pub(crate) fn grapheme_char_end(&self, g_idx: usize) -> usize {
        self.spans[g_idx].char_end
    }

    pub(crate) fn char_col_to_grapheme(&self, char_col: usize) -> usize {
        if char_col >= self.total_chars {
            return self.spans.len();
        }
        for (idx, span) in self.spans.iter().enumerate() {
            if char_col < span.char_end {
                return idx;
            }
        }
        self.spans.len()
    }

    pub(crate) fn grapheme_to_char_col(&self, g_idx: usize, allow_eol: bool) -> usize {
        if self.spans.is_empty() {
            return 0;
        }
        if allow_eol && g_idx >= self.spans.len() {
            return self.total_chars;
        }
        let clamped = g_idx.min(self.spans.len() - 1);
        self.spans[clamped].char_start
    }

    pub(crate) fn first_non_blank_normal_grapheme(&self) -> usize {
        if self.spans.is_empty() {
            return 0;
        }
        for (idx, span) in self.spans.iter().enumerate() {
            if !span.is_blank {
                return idx;
            }
        }
        self.spans.len() - 1
    }

    pub(crate) fn first_non_blank_insert_grapheme(&self) -> usize {
        for (idx, span) in self.spans.iter().enumerate() {
            if !span.is_blank {
                return idx;
            }
        }
        self.spans.len()
    }

    pub(crate) fn last_non_blank_normal_grapheme(&self) -> usize {
        if self.spans.is_empty() {
            return 0;
        }
        for (idx, span) in self.spans.iter().enumerate().rev() {
            if !span.is_blank {
                return idx;
            }
        }
        0
    }

    pub(crate) fn grapheme_display_bounds(&self, g_idx: usize, tabstop: u8) -> (usize, usize) {
        if self.spans.is_empty() || g_idx >= self.spans.len() {
            return (0, 0);
        }
        if self.line_text.bytes().all(|b| (0x20..0x7f).contains(&b)) {
            return (g_idx, g_idx + 1);
        }
        let ts = usize::from(tabstop.max(1));
        let mut dcol = 0usize;
        for idx in 0..g_idx {
            dcol += grapheme_display_width(self.grapheme_str(idx), dcol, ts);
        }
        let gw = grapheme_display_width(self.grapheme_str(g_idx), dcol, ts);
        (dcol, dcol + gw)
    }

    pub(crate) fn display_col_to_grapheme(&self, target_dcol: usize, tabstop: u8) -> usize {
        if self.spans.is_empty() {
            return 0;
        }
        if self.line_text.bytes().all(|b| (0x20..0x7f).contains(&b)) {
            return target_dcol.min(self.spans.len() - 1);
        }
        let ts = usize::from(tabstop.max(1));
        let mut dcol = 0usize;
        for idx in 0..self.spans.len() {
            let gw = grapheme_display_width(self.grapheme_str(idx), dcol, ts);
            if dcol + gw > target_dcol {
                return idx;
            }
            dcol += gw;
        }
        self.spans.len() - 1
    }

    pub(crate) fn total_display_width(&self, tabstop: u8) -> usize {
        if self.spans.is_empty() {
            return 0;
        }
        if self.line_text.bytes().all(|b| (0x20..0x7f).contains(&b)) {
            return self.spans.len();
        }
        let ts = usize::from(tabstop.max(1));
        let mut dcol = 0usize;
        for idx in 0..self.spans.len() {
            dcol += grapheme_display_width(self.grapheme_str(idx), dcol, ts);
        }
        dcol
    }
}

pub(crate) struct LineGraphemeCache {
    cached_row: Option<usize>,
    line: LineGraphemes,
}

impl LineGraphemeCache {
    pub(crate) fn new() -> Self {
        Self {
            cached_row: None,
            line: LineGraphemes::default(),
        }
    }

    pub(crate) fn get(&mut self, buf: &Buffer, row: usize) -> &LineGraphemes {
        if self.cached_row != Some(row) {
            self.line.populate_from(buf, row);
            self.cached_row = Some(row);
        }
        &self.line
    }
}

pub(crate) fn cursor_row_char_col(editor: &EditorState) -> (usize, usize) {
    let rope = editor.active_buffer().rope();
    let clamped = editor.cursor().0.min(rope.len_chars());
    let row = rope.char_to_line(clamped);
    let line_start_char = rope.line_to_char(row);
    (row, clamped.saturating_sub(line_start_char))
}

pub(crate) fn char_idx_to_row_char_col(buf: &Buffer, idx: CharIdx) -> (usize, usize) {
    let rope = buf.rope();
    let clamped = idx.0.min(rope.len_chars());
    let row = rope.char_to_line(clamped);
    let line_start_char = rope.line_to_char(row);
    (row, clamped.saturating_sub(line_start_char))
}

pub(crate) fn set_cursor_row_char_col(editor: &mut EditorState, row: usize, char_col: usize) {
    let char_idx = {
        let buf = editor.active_buffer();
        let last_row = buf.len_lines().max(1) - 1;
        let clamped_row = row.min(last_row);
        let max_chars = line_content_char_len(buf, clamped_row);
        let clamped_col = char_col.min(max_chars);
        buf.rope().line_to_char(clamped_row) + clamped_col
    };
    editor.set_cursor(CharIdx(char_idx));
}

pub(crate) fn current_display_col(editor: &EditorState) -> usize {
    let tabstop = editor.active_window().options.tabstop;
    let (row, char_col) = cursor_row_char_col(editor);
    let lg = LineGraphemes::for_line(editor.active_buffer(), row);
    if lg.is_empty() {
        return 0;
    }
    let g = lg.char_col_to_grapheme(char_col);
    if g >= lg.len() {
        lg.total_display_width(tabstop)
    } else {
        lg.grapheme_display_bounds(g, tabstop).0
    }
}

pub(crate) fn char_display_width(ch: char) -> usize {
    core_char_display_width(ch)
}

fn set_curswant_from_cursor(editor: &EditorState, state: &mut MotionState) {
    state.curswant = Some(current_display_col(editor));
}

pub(crate) fn clamp_cursor_to_normal_grapheme(editor: &mut EditorState) {
    let (row, char_col) = cursor_row_char_col(editor);
    let lg = LineGraphemes::for_line(editor.active_buffer(), row);
    let g_col = lg
        .char_col_to_grapheme(char_col)
        .min(lg.max_normal_grapheme());
    let new_col = lg.grapheme_to_char_col(g_col, false);
    set_cursor_row_char_col(editor, row, new_col);
}

pub(crate) fn line_content_char_len(buf: &Buffer, row: usize) -> usize {
    let rope = buf.rope();
    if row >= rope.len_lines() {
        return 0;
    }
    let slice = rope.line(row);
    let mut len = slice.len_chars();
    if len > 0 && slice.char(len - 1) == '\n' {
        len -= 1;
    }
    if len > 0 && slice.char(len - 1) == '\r' {
        len -= 1;
    }
    len
}

pub(crate) fn is_line_all_vim_blank(buf: &Buffer, row: usize) -> bool {
    let len = line_content_char_len(buf, row);
    buf.rope().line(row).chars().take(len).all(is_vim_blank)
}

pub(crate) fn leading_indent_string(buf: &Buffer, row: usize) -> String {
    let len = line_content_char_len(buf, row);
    if len == 0 {
        return String::new();
    }
    buf.rope()
        .line(row)
        .chars()
        .take(len)
        .take_while(|&ch| ch == ' ' || ch == '\t')
        .collect()
}

/// Executes a standalone cursor motion in Normal, Insert, or Visual mode.
///
/// Returns `true` if the motion succeeded (for jump motions, caller may have recorded jump).
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn execute_motion(
    kind: MotionKind,
    count: usize,
    editor: &mut EditorState,
    state: &mut MotionState,
    allow_eol: bool,
    visual_kind: Option<VisualKind>,
) -> bool {
    let count = count.max(1);
    let is_display_motion = matches!(
        kind,
        MotionKind::VisualLineDown
            | MotionKind::VisualLineUp
            | MotionKind::VisualLineStart
            | MotionKind::VisualFirstNonBlank
            | MotionKind::VisualLineEnd
    );
    if !is_display_motion {
        state.visual_curswant = None;
    }

    match kind {
        MotionKind::Left => {
            move_horizontal(editor, state, -count.cast_signed(), allow_eol);
            true
        }
        MotionKind::Right => {
            move_horizontal(editor, state, count.cast_signed(), allow_eol);
            true
        }
        MotionKind::Down => {
            move_vertical(editor, state, count.cast_signed(), allow_eol);
            true
        }
        MotionKind::Up => {
            move_vertical(editor, state, -count.cast_signed(), allow_eol);
            true
        }
        MotionKind::SpaceForward => {
            move_char_wrapping(editor, state, count.cast_signed(), allow_eol);
            true
        }
        MotionKind::BackspaceBackward => {
            move_char_wrapping(editor, state, -count.cast_signed(), allow_eol);
            true
        }
        MotionKind::WordForward => {
            move_word_forward(editor, state, count, false);
            true
        }
        MotionKind::BigWordForward => {
            move_word_forward(editor, state, count, true);
            true
        }
        MotionKind::WordBack => {
            move_word_back(editor, state, count, false);
            true
        }
        MotionKind::BigWordBack => {
            move_word_back(editor, state, count, true);
            true
        }
        MotionKind::WordEnd => {
            move_word_end(editor, state, count, false);
            true
        }
        MotionKind::BigWordEnd => {
            move_word_end(editor, state, count, true);
            true
        }
        MotionKind::WordEndBack => {
            move_word_end_back(editor, state, count, false);
            true
        }
        MotionKind::BigWordEndBack => {
            move_word_end_back(editor, state, count, true);
            true
        }
        MotionKind::LineStart => {
            let (row, _) = cursor_row_char_col(editor);
            set_cursor_row_char_col(editor, row, 0);
            state.curswant = Some(0);
            true
        }
        MotionKind::FirstNonBlank => {
            let (row, _) = cursor_row_char_col(editor);
            let lg = LineGraphemes::for_line(editor.active_buffer(), row);
            let g_col = lg.first_non_blank_normal_grapheme();
            let char_col = lg.grapheme_to_char_col(g_col, false);
            set_cursor_row_char_col(editor, row, char_col);
            set_curswant_from_cursor(editor, state);
            true
        }
        MotionKind::LineEnd => {
            let (row, _) = cursor_row_char_col(editor);
            let buf = editor.active_buffer();
            let last_row = buf.len_lines().max(1) - 1;
            let target_row = row.saturating_add(count.saturating_sub(1)).min(last_row);
            let lg = LineGraphemes::for_line(buf, target_row);
            let g_col = if allow_eol {
                lg.len()
            } else {
                lg.max_normal_grapheme()
            };
            let char_col = lg.grapheme_to_char_col(g_col, allow_eol);
            set_cursor_row_char_col(editor, target_row, char_col);
            state.curswant = Some(usize::MAX);
            true
        }
        MotionKind::LineLastNonBlank => {
            let (row, _) = cursor_row_char_col(editor);
            let buf = editor.active_buffer();
            let last_row = buf.len_lines().max(1) - 1;
            let target_row = row.saturating_add(count.saturating_sub(1)).min(last_row);
            let lg = LineGraphemes::for_line(buf, target_row);
            let g_col = lg.last_non_blank_normal_grapheme();
            let char_col = lg.grapheme_to_char_col(g_col, false);
            set_cursor_row_char_col(editor, target_row, char_col);
            set_curswant_from_cursor(editor, state);
            true
        }
        MotionKind::ScreenCol => {
            let (row, _) = cursor_row_char_col(editor);
            let tabstop = editor.active_window().options.tabstop;
            let lg = LineGraphemes::for_line(editor.active_buffer(), row);
            let target_dcol = count.saturating_sub(1);
            let g_col = lg.display_col_to_grapheme(target_dcol, tabstop);
            let char_col = lg.grapheme_to_char_col(g_col, false);
            set_cursor_row_char_col(editor, row, char_col);
            set_curswant_from_cursor(editor, state);
            true
        }
        MotionKind::FirstNonBlankDown => {
            move_first_non_blank_line(editor, state, count.cast_signed());
            true
        }
        MotionKind::FirstNonBlankUp => {
            move_first_non_blank_line(editor, state, -count.cast_signed());
            true
        }
        MotionKind::FirstNonBlankLine => {
            move_first_non_blank_line(editor, state, (count.saturating_sub(1)).cast_signed());
            true
        }
        MotionKind::VisualLineDown => {
            move_visual_vertical(editor, state, count.cast_signed(), allow_eol);
            true
        }
        MotionKind::VisualLineUp => {
            move_visual_vertical(editor, state, -count.cast_signed(), allow_eol);
            true
        }
        MotionKind::VisualLineStart => {
            move_visual_line_start(editor, state);
            true
        }
        MotionKind::VisualFirstNonBlank => {
            move_visual_first_non_blank(editor, state);
            true
        }
        MotionKind::VisualLineEnd => {
            move_visual_line_end(editor, state, allow_eol);
            true
        }
        MotionKind::BufferStart(line_1based) => {
            if line_1based.is_some() || visual_kind.is_none() {
                editor.record_jump();
            }
            let last_row = editor.active_buffer().len_lines().max(1) - 1;
            let target_row = match line_1based {
                None => 0,
                Some(n) => n.saturating_sub(1).min(last_row),
            };
            move_to_row_preserving_dcol(editor, state, target_row, allow_eol);
            true
        }
        MotionKind::BufferEnd(line_1based) => {
            editor.record_jump();
            let last_row = editor.active_buffer().len_lines().max(1) - 1;
            let target_row = match line_1based {
                None => last_row,
                Some(n) => n.saturating_sub(1).min(last_row),
            };
            move_to_row_preserving_dcol(editor, state, target_row, allow_eol);
            true
        }
        MotionKind::MatchBracket => {
            if let Some(target) = find_matching_bracket(editor.active_buffer(), editor.cursor()) {
                editor.record_jump();
                editor.set_cursor(target);
                set_curswant_from_cursor(editor, state);
                true
            } else {
                false
            }
        }
        MotionKind::PercentFile => {
            editor.record_jump();
            let total = editor.active_buffer().len_lines().max(1);
            let pct = count.min(100);
            let target_1based = (pct.saturating_mul(total).saturating_add(99)) / 100;
            let target_row = target_1based.saturating_sub(1).min(total - 1);
            let lg = LineGraphemes::for_line(editor.active_buffer(), target_row);
            let g_col = lg.first_non_blank_normal_grapheme();
            let char_col = lg.grapheme_to_char_col(g_col, false);
            set_cursor_row_char_col(editor, target_row, char_col);
            set_curswant_from_cursor(editor, state);
            true
        }
        MotionKind::FindChar { kind: fkind, ch } => {
            state.last_find = Some(LastFindChar { kind: fkind, ch });
            run_find_char(editor, state, fkind, ch, count, false)
        }
        MotionKind::RepeatFindChar { reverse } => {
            let Some(last) = state.last_find else {
                return false;
            };
            let fkind = if reverse {
                invert_find_kind(last.kind)
            } else {
                last.kind
            };
            run_find_char(editor, state, fkind, last.ch, count, true)
        }
        MotionKind::ParagraphForward => {
            editor.record_jump();
            let target = step_paragraph(editor.active_buffer(), editor.cursor(), count, true);
            editor.set_cursor(target);
            set_curswant_from_cursor(editor, state);
            true
        }
        MotionKind::ParagraphBack => {
            editor.record_jump();
            let target = step_paragraph(editor.active_buffer(), editor.cursor(), count, false);
            editor.set_cursor(target);
            set_curswant_from_cursor(editor, state);
            true
        }
        MotionKind::SentenceForward => {
            editor.record_jump();
            let target = step_sentence(editor.active_buffer(), editor.cursor(), count, true);
            editor.set_cursor(target);
            set_curswant_from_cursor(editor, state);
            true
        }
        MotionKind::SentenceBack => {
            editor.record_jump();
            let target = step_sentence(editor.active_buffer(), editor.cursor(), count, false);
            editor.set_cursor(target);
            set_curswant_from_cursor(editor, state);
            true
        }
        MotionKind::WindowTop => {
            editor.record_jump();
            move_window_relative(editor, state, WindowRelPos::Top(count));
            true
        }
        MotionKind::WindowMiddle => {
            editor.record_jump();
            move_window_relative(editor, state, WindowRelPos::Middle);
            true
        }
        MotionKind::WindowBottom => {
            editor.record_jump();
            move_window_relative(editor, state, WindowRelPos::Bottom(count));
            true
        }
        MotionKind::JumpMark { name, linewise } => {
            let Ok(Some(pt)) = editor.jump_to_mark(name) else {
                return false;
            };
            if linewise {
                let lg = LineGraphemes::for_line(editor.active_buffer(), pt.row.0);
                let g = lg.first_non_blank_normal_grapheme();
                let c = lg.grapheme_to_char_col(g, false);
                set_cursor_row_char_col(editor, pt.row.0, c);
            } else {
                clamp_cursor_to_normal_grapheme(editor);
            }
            set_curswant_from_cursor(editor, state);
            true
        }
        MotionKind::AiEdge { right, id } => {
            let n_lines = state.ai_n_lines.unwrap_or(DEFAULT_AI_N_LINES);
            let Some(target) = ai_edge_target(
                editor.active_buffer(),
                editor.cursor(),
                right,
                id,
                count,
                n_lines,
            ) else {
                return false;
            };
            editor.record_jump();
            editor.set_cursor(target);
            clamp_cursor_to_normal_grapheme(editor);
            set_curswant_from_cursor(editor, state);
            true
        }
    }
}

/// Resolves an operator motion target into a [`ResolvedRange`] without mutating `editor` cursor
/// (note: `f`/`F`/`t`/`T` updates `state.last_find`).
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn resolve_motion_range(
    motion: MotionKind,
    count: usize,
    op: &OperatorKind,
    editor: &EditorState,
    state: &mut MotionState,
) -> Option<ResolvedRange> {
    let buf = editor.active_buffer();
    let count = count.max(1);
    let orig_cursor = editor.cursor();
    let (orig_row, orig_char_col) = char_idx_to_row_char_col(buf, orig_cursor);
    let rope = buf.rope();
    let total_lines = buf.len_lines().max(1);

    // Special Vim operator-pending word rules (`cw`/`cW`/`dw`/`dW` on line end).
    if matches!(motion, MotionKind::WordForward | MotionKind::BigWordForward) {
        let big = motion == MotionKind::BigWordForward;
        return resolve_operator_word_forward(buf, orig_row, orig_char_col, count, big, op);
    }

    // Linewise motions
    if matches!(
        motion,
        MotionKind::Down
            | MotionKind::Up
            | MotionKind::FirstNonBlankDown
            | MotionKind::FirstNonBlankUp
            | MotionKind::FirstNonBlankLine
            | MotionKind::BufferStart(_)
            | MotionKind::BufferEnd(_)
            | MotionKind::PercentFile
            | MotionKind::WindowTop
            | MotionKind::WindowMiddle
            | MotionKind::WindowBottom
    ) {
        let target_row = match motion {
            MotionKind::Down | MotionKind::FirstNonBlankDown => {
                step_rows_over_folds(editor, orig_row, count.cast_signed(), total_lines - 1)
            }
            MotionKind::Up | MotionKind::FirstNonBlankUp => {
                step_rows_over_folds(editor, orig_row, -count.cast_signed(), total_lines - 1)
            }
            MotionKind::FirstNonBlankLine => orig_row
                .saturating_add(count.saturating_sub(1))
                .min(total_lines - 1),
            MotionKind::BufferStart(line_1) => match line_1 {
                None => 0,
                Some(n) => n.saturating_sub(1).min(total_lines - 1),
            },
            MotionKind::BufferEnd(line_1) => match line_1 {
                None => total_lines - 1,
                Some(n) => n.saturating_sub(1).min(total_lines - 1),
            },
            MotionKind::PercentFile => {
                let pct = count.min(100);
                let t1 = (pct.saturating_mul(total_lines).saturating_add(99)) / 100;
                t1.saturating_sub(1).min(total_lines - 1)
            }
            MotionKind::WindowTop => window_rel_row(editor, WindowRelPos::Top(count)),
            MotionKind::WindowMiddle => window_rel_row(editor, WindowRelPos::Middle),
            MotionKind::WindowBottom => window_rel_row(editor, WindowRelPos::Bottom(count)),
            _ => unreachable!(),
        };
        let s_row = orig_row.min(target_row);
        let e_row = orig_row.max(target_row);
        return Some(linewise_range(buf, s_row, e_row));
    }

    // LineEnd (`$`) with count > 1 or count == 1
    if motion == MotionKind::LineEnd {
        let target_row = orig_row
            .saturating_add(count.saturating_sub(1))
            .min(total_lines - 1);
        let end_char =
            CharIdx(rope.line_to_char(target_row) + line_content_char_len(buf, target_row));
        return Some(ResolvedRange {
            start: orig_cursor,
            end: end_char.max(orig_cursor),
            start_row: orig_row,
            end_row: target_row,
            shape: RangeShape::Charwise,
        });
    }

    // LineLastNonBlank (`g_`)
    if motion == MotionKind::LineLastNonBlank {
        let target_row = orig_row
            .saturating_add(count.saturating_sub(1))
            .min(total_lines - 1);
        let lg = LineGraphemes::for_line(buf, target_row);
        if lg.is_empty() && target_row == orig_row {
            return None;
        }
        let g = lg.last_non_blank_normal_grapheme();
        let end_col = if lg.is_empty() {
            0
        } else {
            lg.grapheme_char_end(g)
        };
        let target_end = CharIdx(rope.line_to_char(target_row) + end_col);
        let (s, e) = if target_end >= orig_cursor {
            (orig_cursor, target_end)
        } else {
            let target_start = CharIdx(rope.line_to_char(target_row) + lg.grapheme_char_start(g));
            (target_start, orig_cursor)
        };
        return Some(ResolvedRange {
            start: s,
            end: e,
            start_row: orig_row.min(target_row),
            end_row: orig_row.max(target_row),
            shape: RangeShape::Charwise,
        });
    }

    // Right (`l`) on current line: exclusive target up to line_content_char_len
    if motion == MotionKind::Right {
        let lg = LineGraphemes::for_line(buf, orig_row);
        if lg.is_empty() {
            return None;
        }
        let g = lg.char_col_to_grapheme(orig_char_col);
        if g >= lg.len() {
            return None;
        }
        let target_g = (g + count).min(lg.len());
        let end_col = lg.grapheme_to_char_col(target_g, true);
        let line_start = rope.line_to_char(orig_row);
        let end = CharIdx(line_start + end_col);
        if end <= orig_cursor {
            return None;
        }
        return Some(ResolvedRange {
            start: orig_cursor,
            end,
            start_row: orig_row,
            end_row: orig_row,
            shape: RangeShape::Charwise,
        });
    }

    // SpaceForward (`<Space>`) on operator: acts like Right at EOL if at last char of line
    if motion == MotionKind::SpaceForward {
        let lg = LineGraphemes::for_line(buf, orig_row);
        let g = lg.char_col_to_grapheme(orig_char_col);
        if !lg.is_empty() && g + count >= lg.len() && orig_char_col < lg.total_chars {
            // Vim trims at EOL if starting inside line and stepping across newline
            let (dest_row, dest_char) =
                step_char_wrapping(buf, orig_row, orig_char_col, count.cast_signed(), false);
            if dest_row > orig_row {
                let end = CharIdx(rope.line_to_char(orig_row) + lg.total_chars);
                if end > orig_cursor {
                    return Some(ResolvedRange {
                        start: orig_cursor,
                        end,
                        start_row: orig_row,
                        end_row: orig_row,
                        shape: RangeShape::Charwise,
                    });
                }
            }
            let _ = dest_char;
        }
    }

    // Left (`h`)
    if motion == MotionKind::Left {
        let lg = LineGraphemes::for_line(buf, orig_row);
        let g = lg.char_col_to_grapheme(orig_char_col);
        if g == 0 {
            return None;
        }
        let target_g = g.saturating_sub(count);
        let start_col = lg.grapheme_to_char_col(target_g, false);
        let start = CharIdx(rope.line_to_char(orig_row) + start_col);
        return Some(ResolvedRange {
            start,
            end: orig_cursor,
            start_row: orig_row,
            end_row: orig_row,
            shape: RangeShape::Charwise,
        });
    }

    // Compute destination CharIdx and inclusivity for remaining motions
    let inclusive = matches!(
        motion,
        MotionKind::WordEnd
            | MotionKind::BigWordEnd
            | MotionKind::WordEndBack
            | MotionKind::BigWordEndBack
            | MotionKind::MatchBracket
            | MotionKind::FindChar {
                kind: FindCharKind::Forward | FindCharKind::TillForward,
                ..
            }
    );

    let dest: CharIdx = match motion {
        MotionKind::SpaceForward => {
            let (r, c) =
                step_char_wrapping(buf, orig_row, orig_char_col, count.cast_signed(), false);
            CharIdx(rope.line_to_char(r) + c)
        }
        MotionKind::BackspaceBackward => {
            let (r, c) =
                step_char_wrapping(buf, orig_row, orig_char_col, -count.cast_signed(), false);
            CharIdx(rope.line_to_char(r) + c)
        }
        MotionKind::WordBack => {
            let (r, g) = run_step_word_back(buf, orig_row, orig_char_col, count, false);
            let c = LineGraphemes::for_line(buf, r).grapheme_to_char_col(g, false);
            CharIdx(rope.line_to_char(r) + c)
        }
        MotionKind::BigWordBack => {
            let (r, g) = run_step_word_back(buf, orig_row, orig_char_col, count, true);
            let c = LineGraphemes::for_line(buf, r).grapheme_to_char_col(g, false);
            CharIdx(rope.line_to_char(r) + c)
        }
        MotionKind::WordEnd => {
            let (r, g) = run_step_word_end(buf, orig_row, orig_char_col, count, false);
            let c = LineGraphemes::for_line(buf, r).grapheme_to_char_col(g, false);
            CharIdx(rope.line_to_char(r) + c)
        }
        MotionKind::BigWordEnd => {
            let (r, g) = run_step_word_end(buf, orig_row, orig_char_col, count, true);
            let c = LineGraphemes::for_line(buf, r).grapheme_to_char_col(g, false);
            CharIdx(rope.line_to_char(r) + c)
        }
        MotionKind::WordEndBack => {
            let (r, g) = run_step_word_end_back(buf, orig_row, orig_char_col, count, false);
            let c = LineGraphemes::for_line(buf, r).grapheme_to_char_col(g, false);
            CharIdx(rope.line_to_char(r) + c)
        }
        MotionKind::BigWordEndBack => {
            let (r, g) = run_step_word_end_back(buf, orig_row, orig_char_col, count, true);
            let c = LineGraphemes::for_line(buf, r).grapheme_to_char_col(g, false);
            CharIdx(rope.line_to_char(r) + c)
        }
        MotionKind::LineStart => CharIdx(rope.line_to_char(orig_row)),
        MotionKind::FirstNonBlank => {
            let lg = LineGraphemes::for_line(buf, orig_row);
            let g = lg.first_non_blank_normal_grapheme();
            CharIdx(rope.line_to_char(orig_row) + lg.grapheme_to_char_col(g, false))
        }
        MotionKind::ScreenCol => {
            let tabstop = editor.active_window().options.tabstop;
            let lg = LineGraphemes::for_line(buf, orig_row);
            let g = lg.display_col_to_grapheme(count.saturating_sub(1), tabstop);
            CharIdx(rope.line_to_char(orig_row) + lg.grapheme_to_char_col(g, false))
        }
        MotionKind::VisualLineDown => compute_visual_vertical_target(editor, count.cast_signed())?,
        MotionKind::VisualLineUp => compute_visual_vertical_target(editor, -count.cast_signed())?,
        MotionKind::VisualLineStart => compute_visual_line_start_target(editor),
        MotionKind::VisualFirstNonBlank => compute_visual_first_non_blank_target(editor),
        MotionKind::VisualLineEnd => compute_visual_line_end_target(editor),
        MotionKind::MatchBracket => find_matching_bracket(buf, orig_cursor)?,
        MotionKind::FindChar { kind: fkind, ch } => {
            state.last_find = Some(LastFindChar { kind: fkind, ch });
            find_char_target(buf, orig_cursor, fkind, ch, count, false)?
        }
        MotionKind::RepeatFindChar { reverse } => {
            let last = state.last_find?;
            let fkind = if reverse {
                invert_find_kind(last.kind)
            } else {
                last.kind
            };
            let is_incl = matches!(fkind, FindCharKind::Forward | FindCharKind::TillForward);
            let d = find_char_target(buf, orig_cursor, fkind, last.ch, count, true)?;
            return finalize_charwise_range(buf, orig_cursor, d, is_incl);
        }
        MotionKind::ParagraphForward => step_paragraph(buf, orig_cursor, count, true),
        MotionKind::ParagraphBack => step_paragraph(buf, orig_cursor, count, false),
        MotionKind::SentenceForward => step_sentence(buf, orig_cursor, count, true),
        MotionKind::SentenceBack => step_sentence(buf, orig_cursor, count, false),
        MotionKind::JumpMark { name, linewise } => {
            let pt = if name.is_ascii_uppercase() || name.is_ascii_digit() {
                let gm = editor.global_mark(name)?;
                if gm.buffer_id != Some(editor.active_buffer_id()) {
                    return None;
                }
                ruvi_core::coords::BufferPoint::new(gm.row, gm.byte_col)
            } else {
                buf.mark(name)?
            };
            if linewise {
                let s_row = orig_row.min(pt.row.0);
                let e_row = orig_row.max(pt.row.0);
                return Some(linewise_range(buf, s_row, e_row));
            }
            let c = buf.point_to_char(pt);
            return finalize_charwise_range(buf, orig_cursor, c, false);
        }
        MotionKind::AiEdge { right, id } => {
            let n_lines = state.ai_n_lines.unwrap_or(DEFAULT_AI_N_LINES);
            ai_edge_target(buf, orig_cursor, right, id, count, n_lines)?
        }
        MotionKind::Left
        | MotionKind::Right
        | MotionKind::Down
        | MotionKind::Up
        | MotionKind::WordForward
        | MotionKind::BigWordForward
        | MotionKind::LineEnd
        | MotionKind::LineLastNonBlank
        | MotionKind::FirstNonBlankDown
        | MotionKind::FirstNonBlankUp
        | MotionKind::FirstNonBlankLine
        | MotionKind::BufferStart(_)
        | MotionKind::BufferEnd(_)
        | MotionKind::PercentFile
        | MotionKind::WindowTop
        | MotionKind::WindowMiddle
        | MotionKind::WindowBottom => unreachable!(),
    };

    finalize_charwise_range(buf, orig_cursor, dest, inclusive)
}

fn finalize_charwise_range(
    buf: &Buffer,
    orig: CharIdx,
    dest: CharIdx,
    inclusive: bool,
) -> Option<ResolvedRange> {
    let rope = buf.rope();
    if orig == dest && !inclusive {
        return None;
    }

    if dest >= orig {
        let end = if inclusive {
            let (r, c) = char_idx_to_row_char_col(buf, dest);
            let lg = LineGraphemes::for_line(buf, r);
            if lg.is_empty() {
                dest
            } else {
                let g = lg.char_col_to_grapheme(c).min(lg.max_normal_grapheme());
                CharIdx(rope.line_to_char(r) + lg.grapheme_char_end(g))
            }
        } else {
            // Vim exclusive cross-line rule: if both orig and dest are at col 0 on different lines,
            // treat as linewise [orig_row ..= dest_row - 1].
            let (orig_row, orig_col) = char_idx_to_row_char_col(buf, orig);
            let (dest_row, dest_col) = char_idx_to_row_char_col(buf, dest);
            if orig_col == 0 && dest_col == 0 && dest_row > orig_row {
                return Some(linewise_range(buf, orig_row, dest_row - 1));
            }
            dest
        };
        if end <= orig {
            return None;
        }
        let (s_row, _) = char_idx_to_row_char_col(buf, orig);
        let (e_row, _) = char_idx_to_row_char_col(buf, CharIdx(end.0.saturating_sub(1)));
        Some(ResolvedRange {
            start: orig,
            end,
            start_row: s_row,
            end_row: e_row,
            shape: RangeShape::Charwise,
        })
    } else {
        // Backward motion: inclusive includes orig grapheme; exclusive stops at orig.
        let end = if inclusive {
            let (r, c) = char_idx_to_row_char_col(buf, orig);
            let lg = LineGraphemes::for_line(buf, r);
            if lg.is_empty() {
                orig
            } else {
                let g = lg.char_col_to_grapheme(c).min(lg.max_normal_grapheme());
                CharIdx(rope.line_to_char(r) + lg.grapheme_char_end(g))
            }
        } else {
            orig
        };
        let (s_row, _) = char_idx_to_row_char_col(buf, dest);
        let (e_row, _) = char_idx_to_row_char_col(buf, CharIdx(end.0.saturating_sub(1)));
        Some(ResolvedRange {
            start: dest,
            end,
            start_row: s_row,
            end_row: e_row,
            shape: RangeShape::Charwise,
        })
    }
}

#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn resolve_operator_word_forward(
    buf: &Buffer,
    orig_row: usize,
    orig_char_col: usize,
    count: usize,
    big: bool,
    op: &OperatorKind,
) -> Option<ResolvedRange> {
    let rope = buf.rope();
    let num_lines = buf.len_lines().max(1);
    let mut cache = LineGraphemeCache::new();
    let orig_lg = cache.get(buf, orig_row);
    let orig_g = orig_lg.char_col_to_grapheme(orig_char_col);
    let orig_idx = CharIdx(rope.line_to_char(orig_row) + orig_char_col);

    // Special `cw` / `cW` rule: when starting on non-whitespace, change ends at the end of
    // the word (like `ce`/`cE`) rather than eating trailing whitespace.
    if *op == OperatorKind::Change {
        let on_non_ws = !orig_lg.is_empty()
            && orig_g < orig_lg.len()
            && orig_lg.class_at(orig_g) != CharClass::Whitespace;
        if on_non_ws {
            let (er, eg) = run_step_word_end(buf, orig_row, orig_char_col, count, big);
            let e_lg = LineGraphemes::for_line(buf, er);
            let end_col = if e_lg.is_empty() {
                0
            } else {
                e_lg.grapheme_char_end(eg.min(e_lg.max_normal_grapheme()))
            };
            let end_idx = CharIdx(rope.line_to_char(er) + end_col);
            if end_idx > orig_idx {
                return Some(ResolvedRange {
                    start: orig_idx,
                    end: end_idx,
                    start_row: orig_row,
                    end_row: er,
                    shape: RangeShape::Charwise,
                });
            }
            return None;
        }
    }

    // Standard `w`/`W` forward steps:
    let mut r = orig_row;
    let mut g = orig_g;
    for step_idx in 0..count {
        let is_last_step = step_idx + 1 == count;
        let line = cache.get(buf, r);
        let len = line.len();
        if len == 0 {
            if r + 1 >= num_lines {
                break;
            }
            if is_last_step && r == orig_row && count == 1 {
                // `dw` on an empty line deletes the line break
                let next_start = CharIdx(rope.line_to_char(r + 1));
                return Some(ResolvedRange {
                    start: orig_idx,
                    end: next_start,
                    start_row: orig_row,
                    end_row: orig_row,
                    shape: RangeShape::Charwise,
                });
            }
            let (nr, ng) = advance_to_next_line_word(buf, num_lines, r + 1, &mut cache);
            r = nr;
            g = ng;
            continue;
        }

        let mut cg = g.min(len - 1);
        let c0 = line.class_at(cg);
        if c0 != CharClass::Whitespace {
            while cg < len && same_word_class(line.class_at(cg), c0, big) {
                cg += 1;
            }
        }
        while cg < len && line.class_at(cg) == CharClass::Whitespace {
            cg += 1;
        }
        if cg < len {
            g = cg;
        } else if r + 1 >= num_lines {
            // Reached EOF on same line: include up to end of line
            let end_idx = CharIdx(rope.line_to_char(r) + line.total_chars);
            if end_idx > orig_idx {
                return Some(ResolvedRange {
                    start: orig_idx,
                    end: end_idx,
                    start_row: orig_row,
                    end_row: r,
                    shape: RangeShape::Charwise,
                });
            }
            return None;
        } else if is_last_step {
            // Trailing whitespace / word at end of line: stop at end of current line `r`
            let end_idx = CharIdx(rope.line_to_char(r) + line.total_chars);
            if end_idx > orig_idx {
                return Some(ResolvedRange {
                    start: orig_idx,
                    end: end_idx,
                    start_row: orig_row,
                    end_row: r,
                    shape: RangeShape::Charwise,
                });
            }
            // Empty-ish whitespace-only line where orig was at EOL? Fallback to next line
            let (nr, ng) = advance_to_next_line_word(buf, num_lines, r + 1, &mut cache);
            r = nr;
            g = ng;
        } else {
            let (nr, ng) = advance_to_next_line_word(buf, num_lines, r + 1, &mut cache);
            r = nr;
            g = ng;
        }
    }

    let dest_lg = cache.get(buf, r);
    let dest_col = dest_lg.grapheme_to_char_col(g, false);
    let dest_idx = CharIdx(rope.line_to_char(r) + dest_col);
    if dest_idx <= orig_idx {
        None
    } else {
        Some(ResolvedRange {
            start: orig_idx,
            end: dest_idx,
            start_row: orig_row,
            end_row: r,
            shape: RangeShape::Charwise,
        })
    }
}

pub(crate) fn linewise_range(buf: &Buffer, start_row: usize, end_row: usize) -> ResolvedRange {
    let rope = buf.rope();
    let last_row = buf.len_lines().max(1) - 1;
    let s_row = start_row.min(last_row);
    let e_row = end_row.min(last_row).max(s_row);
    let start = CharIdx(rope.line_to_char(s_row));
    let end = if e_row + 1 < rope.len_lines() {
        CharIdx(rope.line_to_char(e_row + 1))
    } else {
        CharIdx(rope.len_chars())
    };
    ResolvedRange {
        start,
        end,
        start_row: s_row,
        end_row: e_row,
        shape: RangeShape::Linewise,
    }
}

/// `mini.ai`'s default `n_lines` in Rue's setup.
pub const DEFAULT_AI_N_LINES: usize = 500;

/// Converts a buffer [`CharIdx`] into an `ai` position.
pub(crate) fn char_to_ai_pos(buf: &Buffer, idx: CharIdx) -> AiPos {
    let (row, char_col) = char_idx_to_row_char_col(buf, idx);
    let content = ai::line_content(buf, row);
    let byte_col: usize = content.chars().take(char_col).map(char::len_utf8).sum();
    AiPos {
        line: row + 1,
        col: byte_col + 1,
    }
}

/// The char at an `ai` position (`col` past the content means the line break).
pub(crate) fn ai_pos_to_char(buf: &Buffer, pos: AiPos, after: bool) -> CharIdx {
    let rope = buf.rope();
    let row = pos
        .line
        .saturating_sub(1)
        .min(rope.len_lines().saturating_sub(1));
    let line_start = rope.line_to_char(row);
    let content = ai::line_content(buf, row);
    let byte = pos.col.saturating_sub(1);
    if byte >= content.len() {
        if !after {
            return CharIdx(line_start + content.chars().count());
        }
        return if row + 1 < rope.len_lines() {
            CharIdx(rope.line_to_char(row + 1))
        } else {
            CharIdx(rope.len_chars())
        };
    }
    let mut start_byte = byte;
    while !content.is_char_boundary(start_byte) {
        start_byte -= 1;
    }
    let chars_before = content[..start_byte].chars().count();
    CharIdx(line_start + chars_before + usize::from(after))
}

/// `mini.ai` region of `id` as a charwise range (end exclusive; may be empty).
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_ai_object(
    buf: &Buffer,
    id: char,
    inner: bool,
    search: AiSearch,
    count: usize,
    n_lines: usize,
    reference: (CharIdx, Option<CharIdx>),
) -> Option<ResolvedRange> {
    let region = ai::find_textobject(
        buf,
        AiFind {
            id,
            inner,
            search,
            n_times: count.max(1),
            n_lines,
            reference: AiRegion {
                from: char_to_ai_pos(buf, reference.0),
                to: reference.1.map(|c| char_to_ai_pos(buf, c)),
            },
        },
    )?;
    let start = ai_pos_to_char(buf, region.from, false);
    let end = region.to.map_or(start, |to| ai_pos_to_char(buf, to, true));
    let rope = buf.rope();
    let end_row = if end > start {
        rope.char_to_line(end.0 - 1)
    } else {
        rope.char_to_line(start.0.min(rope.len_chars()))
    };
    Some(ResolvedRange {
        start,
        end,
        start_row: rope.char_to_line(start.0.min(rope.len_chars())),
        end_row,
        shape: RangeShape::Charwise,
    })
}

/// `MiniAi.move_cursor`: the left/right edge of the `a` object `id`. When
/// the cursor is already on that edge, jumps to the next object's edge.
fn ai_edge_target(
    buf: &Buffer,
    cursor: CharIdx,
    right: bool,
    id: char,
    count: usize,
    n_lines: usize,
) -> Option<CharIdx> {
    let reference = AiRegion {
        from: char_to_ai_pos(buf, cursor),
        to: None,
    };
    let find = |n_times: usize| {
        ai::find_textobject(
            buf,
            AiFind {
                id,
                inner: false,
                search: AiSearch::CoverOrNext,
                n_times,
                n_lines,
                reference,
            },
        )
    };
    let side = |r: AiRegion| {
        if right {
            r.to.unwrap_or(r.from)
        } else {
            r.from
        }
    };
    let single = find(1)?;
    let mut n_times = count.max(1);
    if side(single) == reference.from {
        n_times += 1;
    }
    let pos = if n_times > 1 {
        side(find(n_times)?)
    } else {
        side(single)
    };
    Some(ai_pos_to_char(buf, pos, false))
}

/// Resolves a [`TextObjectSpec`] around `cursor` into a [`ResolvedRange`].
pub(crate) fn resolve_text_object(
    spec: TextObjectSpec,
    count: usize,
    n_lines: usize,
    buf: &Buffer,
    cursor: CharIdx,
) -> Option<ResolvedRange> {
    let count = count.max(1);
    match spec.kind {
        TextObjectKind::Ai { id, search } => {
            resolve_ai_object(buf, id, spec.inner, search, count, n_lines, (cursor, None))
        }
        TextObjectKind::Word => resolve_word_object(spec.inner, count, false, buf, cursor),
        TextObjectKind::BigWord => resolve_word_object(spec.inner, count, true, buf, cursor),
        TextObjectKind::Paragraph => Some(resolve_paragraph_object(spec.inner, count, buf, cursor)),
        TextObjectKind::Sentence => resolve_sentence_object(spec.inner, count, buf, cursor),
        TextObjectKind::Paren => resolve_pair_object(spec.inner, count, '(', ')', buf, cursor),
        TextObjectKind::Bracket => resolve_pair_object(spec.inner, count, '[', ']', buf, cursor),
        TextObjectKind::Brace => resolve_pair_object(spec.inner, count, '{', '}', buf, cursor),
        TextObjectKind::Angle => resolve_pair_object(spec.inner, count, '<', '>', buf, cursor),
        TextObjectKind::DoubleQuote => resolve_quote_object(spec.inner, '"', buf, cursor),
        TextObjectKind::SingleQuote => resolve_quote_object(spec.inner, '\'', buf, cursor),
        TextObjectKind::Backtick => resolve_quote_object(spec.inner, '`', buf, cursor),
    }
}

fn resolve_word_object(
    inner: bool,
    count: usize,
    big: bool,
    buf: &Buffer,
    cursor: CharIdx,
) -> Option<ResolvedRange> {
    let rope = buf.rope();
    let (row, char_col) = char_idx_to_row_char_col(buf, cursor);
    let lg = LineGraphemes::for_line(buf, row);
    if lg.is_empty() {
        return None;
    }
    let g = lg
        .char_col_to_grapheme(char_col)
        .min(lg.max_normal_grapheme());
    let cls = lg.class_at(g);
    let mut start_g = g;
    while start_g > 0 && same_word_class(lg.class_at(start_g - 1), cls, big) {
        start_g -= 1;
    }
    let mut end_g = g;
    while end_g + 1 < lg.len() && same_word_class(lg.class_at(end_g + 1), cls, big) {
        end_g += 1;
    }

    if count > 1 {
        for _ in 1..count {
            if end_g + 1 >= lg.len() {
                break;
            }
            end_g += 1;
            let next_cls = lg.class_at(end_g);
            while end_g + 1 < lg.len() && same_word_class(lg.class_at(end_g + 1), next_cls, big) {
                end_g += 1;
            }
        }
    }

    if !inner {
        if cls == CharClass::Whitespace {
            // `aw` starting on whitespace includes following word
            if end_g + 1 < lg.len() {
                end_g += 1;
                let wcls = lg.class_at(end_g);
                while end_g + 1 < lg.len() && same_word_class(lg.class_at(end_g + 1), wcls, big) {
                    end_g += 1;
                }
            }
        } else {
            let mut trail = end_g;
            while trail + 1 < lg.len() && lg.class_at(trail + 1) == CharClass::Whitespace {
                trail += 1;
            }
            if trail > end_g {
                end_g = trail;
            } else {
                while start_g > 0 && lg.class_at(start_g - 1) == CharClass::Whitespace {
                    start_g -= 1;
                }
            }
        }
    }

    let line_start = rope.line_to_char(row);
    let start = CharIdx(line_start + lg.grapheme_char_start(start_g));
    let end = CharIdx(line_start + lg.grapheme_char_end(end_g));
    Some(ResolvedRange {
        start,
        end,
        start_row: row,
        end_row: row,
        shape: RangeShape::Charwise,
    })
}

fn is_paragraph_blank(buf: &Buffer, row: usize) -> bool {
    line_content_char_len(buf, row) == 0
}

fn resolve_paragraph_object(
    inner: bool,
    count: usize,
    buf: &Buffer,
    cursor: CharIdx,
) -> ResolvedRange {
    let total = buf.len_lines().max(1);
    let (row, _) = char_idx_to_row_char_col(buf, cursor);
    let cur_blank = is_paragraph_blank(buf, row);

    let mut start_row = row;
    while start_row > 0 && is_paragraph_blank(buf, start_row - 1) == cur_blank {
        start_row -= 1;
    }

    let mut end_row = row;
    while end_row + 1 < total && is_paragraph_blank(buf, end_row + 1) == cur_blank {
        end_row += 1;
    }

    if count > 1 {
        for _ in 1..count {
            if end_row + 1 >= total {
                break;
            }
            end_row += 1;
            let next_blank = is_paragraph_blank(buf, end_row);
            while end_row + 1 < total && is_paragraph_blank(buf, end_row + 1) == next_blank {
                end_row += 1;
            }
        }
    }

    if !inner {
        if end_row + 1 < total {
            let next_blank = is_paragraph_blank(buf, end_row + 1);
            if cur_blank != next_blank {
                end_row += 1;
                while end_row + 1 < total && is_paragraph_blank(buf, end_row + 1) == next_blank {
                    end_row += 1;
                }
            }
        } else if start_row > 0 {
            let prev_blank = is_paragraph_blank(buf, start_row - 1);
            if cur_blank != prev_blank {
                start_row -= 1;
                while start_row > 0 && is_paragraph_blank(buf, start_row - 1) == prev_blank {
                    start_row -= 1;
                }
            }
        }
    }

    linewise_range(buf, start_row, end_row)
}

fn resolve_sentence_object(
    inner: bool,
    count: usize,
    buf: &Buffer,
    cursor: CharIdx,
) -> Option<ResolvedRange> {
    let text = buf.rope().to_string();
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let idx = cursor.0.min(chars.len().saturating_sub(1));

    // Collect sentence boundaries (start, inner_end, outer_end)
    let sentences = compute_sentence_spans(&chars);
    if sentences.is_empty() {
        return None;
    }

    let mut found_idx = 0usize;
    for (i, &(s, ie, oe)) in sentences.iter().enumerate() {
        if idx >= s && idx < oe {
            found_idx = i;
            break;
        }
        if idx < s {
            found_idx = i;
            break;
        }
        let _ = ie;
        found_idx = i;
    }

    let end_idx = (found_idx + count - 1).min(sentences.len() - 1);
    let s = sentences[found_idx].0;
    let e = if inner {
        sentences[end_idx].1
    } else {
        sentences[end_idx].2
    };
    if e <= s {
        return None;
    }
    let (s_row, _) = char_idx_to_row_char_col(buf, CharIdx(s));
    let (e_row, _) = char_idx_to_row_char_col(buf, CharIdx(e.saturating_sub(1)));
    Some(ResolvedRange {
        start: CharIdx(s),
        end: CharIdx(e),
        start_row: s_row,
        end_row: e_row,
        shape: RangeShape::Charwise,
    })
}

fn compute_sentence_spans(chars: &[char]) -> Vec<(usize, usize, usize)> {
    let n = chars.len();
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < n {
        while i < n && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        let start = i;
        while i < n {
            if chars[i] == '\n' && i + 1 < n && chars[i + 1] == '\n' {
                break;
            }
            if matches!(chars[i], '.' | '!' | '?') {
                let mut j = i + 1;
                while j < n && matches!(chars[j], ')' | ']' | '"' | '\'') {
                    j += 1;
                }
                if j >= n || chars[j].is_whitespace() {
                    i = j;
                    break;
                }
            }
            i += 1;
        }
        let inner_end = i;
        while i < n && chars[i].is_whitespace() && chars[i] != '\n' {
            i += 1;
        }
        let outer_end = i;
        spans.push((start, inner_end, outer_end));
    }
    spans
}

fn resolve_pair_object(
    inner: bool,
    count: usize,
    open: char,
    close: char,
    buf: &Buffer,
    cursor: CharIdx,
) -> Option<ResolvedRange> {
    let rope = buf.rope();
    let total_chars = rope.len_chars();
    if total_chars == 0 {
        return None;
    }
    let cur = cursor.0.min(total_chars - 1);

    let find_enclosing_open = |start_idx: usize, skip_close_at_start: bool| -> Option<usize> {
        let mut depth = 0isize;
        let mut chars = rope.chars_at(start_idx + 1);
        let mut idx = start_idx;
        loop {
            let ch = chars.prev()?;
            if ch == close && !(skip_close_at_start && idx == start_idx) {
                depth += 1;
            } else if ch == open {
                if depth == 0 {
                    return Some(idx);
                }
                depth -= 1;
            }
            if idx == 0 {
                return None;
            }
            idx -= 1;
        }
    };

    let find_matching_close = |op: usize| -> Option<usize> {
        let mut d = 0usize;
        for (offset, ch) in rope.chars_at(op).enumerate() {
            if ch == open {
                d += 1;
            } else if ch == close {
                d -= 1;
                if d == 0 {
                    return Some(op + offset);
                }
            }
        }
        None
    };

    // Search outward for enclosing pair; if cursor is on `open`, include it;
    // if not enclosed, search forward on current line for `open`.
    let mut open_pos = None;
    let mut close_pos = None;

    if let Some(mut op) = find_enclosing_open(cur, true) {
        for _ in 1..count {
            if op == 0 {
                return None;
            }
            op = find_enclosing_open(op - 1, false)?;
        }
        if let Some(cl) = find_matching_close(op) {
            open_pos = Some(op);
            close_pos = Some(cl);
        }
    }

    // Fallback: search forward on the current line for `open`
    if open_pos.is_none() || close_pos.is_none() {
        let (row, _) = char_idx_to_row_char_col(buf, cursor);
        let line_end = rope.line_to_char(row) + line_content_char_len(buf, row);
        let mut forward_open = None;
        for (offset, ch) in rope
            .chars_at(cur)
            .take(line_end.saturating_sub(cur))
            .enumerate()
        {
            if ch == open {
                forward_open = Some(cur + offset);
                break;
            }
        }
        if let Some(op) = forward_open
            && let Some(cl) = find_matching_close(op)
        {
            open_pos = Some(op);
            close_pos = Some(cl);
        }
    }

    let (op, cl) = (open_pos?, close_pos?);
    let (s, e) = if inner { (op + 1, cl) } else { (op, cl + 1) };
    let (s_row, _) = char_idx_to_row_char_col(buf, CharIdx(s));
    let (e_row, _) = char_idx_to_row_char_col(buf, CharIdx(e.saturating_sub(1)));
    Some(ResolvedRange {
        start: CharIdx(s),
        end: CharIdx(e),
        start_row: s_row,
        end_row: e_row,
        shape: RangeShape::Charwise,
    })
}

fn resolve_quote_object(
    inner: bool,
    quote: char,
    buf: &Buffer,
    cursor: CharIdx,
) -> Option<ResolvedRange> {
    let (row, char_col) = char_idx_to_row_char_col(buf, cursor);
    let line_start = buf.rope().line_to_char(row);
    let content_len = line_content_char_len(buf, row);
    if content_len == 0 {
        return None;
    }
    let line_chars: Vec<char> = buf.rope().line(row).chars().take(content_len).collect();

    // Collect unescaped quote indices on the current line
    let mut quotes = Vec::new();
    let mut escaped = false;
    for (i, &ch) in line_chars.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == quote {
            quotes.push(i);
        }
    }

    // Pair consecutive quotes: (q[0], q[1]), (q[2], q[3]), ...
    let mut selected = None;
    for &[a, b] in quotes.as_chunks::<2>().0 {
        if char_col <= b {
            selected = Some((a, b));
            break;
        }
    }
    // If cursor is past the last pair, try checking if inside overlapping? No, Vim only pairs sequentially unless on a quote.
    let (q_open, q_close) = selected?;

    let (mut s, mut e) = if inner {
        (q_open + 1, q_close)
    } else {
        (q_open, q_close + 1)
    };
    if !inner {
        let mut trail = e;
        while trail < content_len && is_vim_blank(line_chars[trail]) {
            trail += 1;
        }
        if trail > e {
            e = trail;
        } else {
            while s > 0 && is_vim_blank(line_chars[s - 1]) {
                s -= 1;
            }
        }
    }

    Some(ResolvedRange {
        start: CharIdx(line_start + s),
        end: CharIdx(line_start + e),
        start_row: row,
        end_row: row,
        shape: RangeShape::Charwise,
    })
}

// --- Internal Motion Implementations ---

fn move_horizontal(
    editor: &mut EditorState,
    state: &mut MotionState,
    delta: isize,
    allow_eol: bool,
) {
    let (row, cur_char_col) = cursor_row_char_col(editor);
    let lg = LineGraphemes::for_line(editor.active_buffer(), row);
    let g_col = lg.char_col_to_grapheme(cur_char_col);
    let max_g = if allow_eol {
        lg.len()
    } else {
        lg.max_normal_grapheme()
    };
    let new_g = if delta < 0 {
        g_col.saturating_sub(delta.unsigned_abs())
    } else {
        g_col.saturating_add(delta.cast_unsigned()).min(max_g)
    };
    let new_char_col = lg.grapheme_to_char_col(new_g, allow_eol);
    set_cursor_row_char_col(editor, row, new_char_col);
    set_curswant_from_cursor(editor, state);
}

fn move_to_row_preserving_dcol(
    editor: &mut EditorState,
    state: &mut MotionState,
    target_row: usize,
    allow_eol: bool,
) {
    let tabstop = editor.active_window().options.tabstop;
    let buf = editor.active_buffer();
    let last_row = buf.len_lines().max(1) - 1;
    let clamped_row = target_row.min(last_row);
    let want_dcol = state
        .curswant
        .unwrap_or_else(|| current_display_col(editor));
    let target_lg = LineGraphemes::for_line(buf, clamped_row);
    let new_g = if allow_eol && want_dcol >= target_lg.total_display_width(tabstop) {
        target_lg.len()
    } else {
        target_lg.display_col_to_grapheme(want_dcol, tabstop)
    };
    let new_char_col = target_lg.grapheme_to_char_col(new_g, allow_eol);
    set_cursor_row_char_col(editor, clamped_row, new_char_col);
    state.curswant = Some(want_dcol);
}

fn move_vertical(editor: &mut EditorState, state: &mut MotionState, delta: isize, allow_eol: bool) {
    let (row, _) = cursor_row_char_col(editor);
    let last_row = editor.active_buffer().len_lines().max(1) - 1;
    let target_row = step_rows_over_folds(editor, row, delta, last_row);
    move_to_row_preserving_dcol(editor, state, target_row, allow_eol);
}

/// Steps `delta` lines from `row` (clamped to `0..=last_row`), counting each
/// closed fold as one line and landing on a fold's first line, like Vim's
/// `j`/`k` over closed folds.
pub(crate) fn step_rows_over_folds(
    editor: &EditorState,
    row: usize,
    delta: isize,
    last_row: usize,
) -> usize {
    if editor.closed_folds().is_empty() {
        return if delta < 0 {
            row.saturating_sub(delta.unsigned_abs())
        } else {
            row.saturating_add(delta.unsigned_abs()).min(last_row)
        };
    }
    let mut r = row;
    for _ in 0..delta.unsigned_abs().min(last_row + 1) {
        let (start, end) = editor.closed_fold_at(r).unwrap_or((r, r));
        if delta < 0 {
            if start == 0 {
                break;
            }
            r = start - 1;
        } else {
            if end >= last_row {
                break;
            }
            r = end + 1;
        }
    }
    if r == row {
        return row;
    }
    editor.closed_fold_at(r).map_or(r, |(start, _)| start)
}

/// Widens a non-Visual operator range touching a closed fold to whole lines
/// covering the fold, as Vim includes a closed fold as a whole.
pub(crate) fn extend_range_over_folds(editor: &EditorState, range: ResolvedRange) -> ResolvedRange {
    if editor.closed_folds().is_empty() {
        return range;
    }
    let start = editor.closed_fold_at(range.start_row).map(|(s, _)| s);
    let end = editor.closed_fold_at(range.end_row).map(|(_, e)| e);
    if start.is_none() && end.is_none() {
        return range;
    }
    linewise_range(
        editor.active_buffer(),
        start.unwrap_or(range.start_row),
        end.unwrap_or(range.end_row),
    )
}

fn move_char_wrapping(
    editor: &mut EditorState,
    state: &mut MotionState,
    delta: isize,
    allow_eol: bool,
) {
    let (row, cur_char_col) = cursor_row_char_col(editor);
    let (dest_row, dest_col) =
        step_char_wrapping(editor.active_buffer(), row, cur_char_col, delta, allow_eol);
    set_cursor_row_char_col(editor, dest_row, dest_col);
    set_curswant_from_cursor(editor, state);
}

fn step_char_wrapping(
    buf: &Buffer,
    mut row: usize,
    cur_char_col: usize,
    delta: isize,
    allow_eol: bool,
) -> (usize, usize) {
    let num_lines = buf.len_lines().max(1);
    let mut cache = LineGraphemeCache::new();
    let mut g = cache.get(buf, row).char_col_to_grapheme(cur_char_col);
    let steps = delta.unsigned_abs();
    if delta >= 0 {
        for _ in 0..steps {
            let len = cache.get(buf, row).len();
            let max_g = if allow_eol {
                len
            } else {
                len.saturating_sub(1)
            };
            if g < max_g {
                g += 1;
            } else if row + 1 < num_lines {
                row += 1;
                g = 0;
            } else {
                break;
            }
        }
    } else {
        for _ in 0..steps {
            if g > 0 {
                g -= 1;
            } else if row > 0 {
                row -= 1;
                let prev_len = cache.get(buf, row).len();
                g = if allow_eol {
                    prev_len
                } else {
                    prev_len.saturating_sub(1)
                };
            } else {
                break;
            }
        }
    }
    let char_col = cache.get(buf, row).grapheme_to_char_col(g, allow_eol);
    (row, char_col)
}

fn move_first_non_blank_line(editor: &mut EditorState, state: &mut MotionState, delta: isize) {
    let (row, _) = cursor_row_char_col(editor);
    let last_row = editor.active_buffer().len_lines().max(1) - 1;
    let target_row = step_rows_over_folds(editor, row, delta, last_row);
    let buf = editor.active_buffer();
    let lg = LineGraphemes::for_line(buf, target_row);
    let g_col = lg.first_non_blank_normal_grapheme();
    let char_col = lg.grapheme_to_char_col(g_col, false);
    set_cursor_row_char_col(editor, target_row, char_col);
    set_curswant_from_cursor(editor, state);
}

fn move_visual_vertical(
    editor: &mut EditorState,
    state: &mut MotionState,
    delta: isize,
    allow_eol: bool,
) {
    let buf = editor.active_buffer();
    let rope = buf.rope();
    let (row, byte_col) = editor.cursor_row_byte_col();
    let dm = editor.active_window().display_map();
    let total_vrows = dm.visual_line_count();
    if total_vrows == 0 {
        return;
    }
    let vp = dm.buffer_to_visual(row, byte_col, rope);
    let want_col = state.visual_curswant.unwrap_or(vp.col.0);
    let target_vrow = if delta < 0 {
        vp.row.0.saturating_sub(delta.unsigned_abs())
    } else {
        vp.row
            .0
            .saturating_add(delta.cast_unsigned())
            .min(total_vrows - 1)
    };
    let bp = dm.visual_to_buffer(VisualRow(target_vrow), DisplayCol(want_col), rope);
    let line_start_char = rope.line_to_char(bp.row.0);
    let line_start_byte = rope.line_to_byte(bp.row.0);
    let raw_char = rope.byte_to_char((line_start_byte + bp.byte_col).min(buf.len_bytes()));
    let rel_char = raw_char.saturating_sub(line_start_char);
    let lg = LineGraphemes::for_line(buf, bp.row.0);
    let g = lg.char_col_to_grapheme(rel_char);
    let max_g = if allow_eol {
        lg.len()
    } else {
        lg.max_normal_grapheme()
    };
    let clamped_g = g.min(max_g);
    let final_char_col = lg.grapheme_to_char_col(clamped_g, allow_eol);
    set_cursor_row_char_col(editor, bp.row.0, final_char_col);
    state.visual_curswant = Some(want_col);
    set_curswant_from_cursor(editor, state);
}

fn compute_visual_vertical_target(editor: &EditorState, delta: isize) -> Option<CharIdx> {
    let buf = editor.active_buffer();
    let rope = buf.rope();
    let (row, byte_col) = editor.cursor_row_byte_col();
    let dm = editor.active_window().display_map();
    let total_vrows = dm.visual_line_count();
    if total_vrows == 0 {
        return None;
    }
    let vp = dm.buffer_to_visual(row, byte_col, rope);
    let target_vrow = if delta < 0 {
        vp.row.0.saturating_sub(delta.unsigned_abs())
    } else {
        vp.row
            .0
            .saturating_add(delta.cast_unsigned())
            .min(total_vrows - 1)
    };
    let bp = dm.visual_to_buffer(VisualRow(target_vrow), vp.col, rope);
    Some(buf.point_to_char(bp))
}

fn compute_visual_line_start_target(editor: &EditorState) -> CharIdx {
    let buf = editor.active_buffer();
    let rope = buf.rope();
    let (row, byte_col) = editor.cursor_row_byte_col();
    let dm = editor.active_window().display_map();
    let vp = dm.buffer_to_visual(row, byte_col, rope);
    let bp = dm.visual_to_buffer(vp.row, DisplayCol(0), rope);
    buf.point_to_char(bp)
}

fn move_visual_line_start(editor: &mut EditorState, state: &mut MotionState) {
    let target = compute_visual_line_start_target(editor);
    editor.set_cursor(target);
    set_curswant_from_cursor(editor, state);
    let (br, bc) = editor.cursor_row_byte_col();
    let vp = editor.active_window().display_map().buffer_to_visual(
        br,
        bc,
        editor.active_buffer().rope(),
    );
    state.visual_curswant = Some(vp.col.0);
}

fn compute_visual_first_non_blank_target(editor: &EditorState) -> CharIdx {
    let buf = editor.active_buffer();
    let rope = buf.rope();
    let (row, byte_col) = editor.cursor_row_byte_col();
    let dm = editor.active_window().display_map();
    let vp = dm.buffer_to_visual(row, byte_col, rope);
    let Some(entry) = dm.visual_row(vp.row) else {
        return editor.cursor();
    };
    let line_str = rope.line(entry.buffer_row.0).to_string();
    let seg_end = entry.byte_range.end.min(line_str.len());
    let seg_start = entry.byte_range.start.min(seg_end);
    let seg = &line_str[seg_start..seg_end];
    let mut target_byte = seg_start;
    for (rel, g) in seg.grapheme_indices(true) {
        if !g.chars().all(is_vim_blank) {
            target_byte = seg_start + rel;
            break;
        }
        target_byte = seg_start + rel;
    }
    let line_start_byte = rope.line_to_byte(entry.buffer_row.0);
    CharIdx(rope.byte_to_char((line_start_byte + target_byte).min(buf.len_bytes())))
}

fn move_visual_first_non_blank(editor: &mut EditorState, state: &mut MotionState) {
    let target = compute_visual_first_non_blank_target(editor);
    editor.set_cursor(target);
    set_curswant_from_cursor(editor, state);
    let (br, bc) = editor.cursor_row_byte_col();
    let vp = editor.active_window().display_map().buffer_to_visual(
        br,
        bc,
        editor.active_buffer().rope(),
    );
    state.visual_curswant = Some(vp.col.0);
}

fn compute_visual_line_end_target(editor: &EditorState) -> CharIdx {
    let buf = editor.active_buffer();
    let rope = buf.rope();
    let (row, byte_col) = editor.cursor_row_byte_col();
    let dm = editor.active_window().display_map();
    let vp = dm.buffer_to_visual(row, byte_col, rope);
    let bp = dm.visual_to_buffer(vp.row, DisplayCol(usize::MAX), rope);
    buf.point_to_char(bp)
}

fn move_visual_line_end(editor: &mut EditorState, state: &mut MotionState, allow_eol: bool) {
    let target = compute_visual_line_end_target(editor);
    editor.set_cursor(target);
    if !allow_eol {
        clamp_cursor_to_normal_grapheme(editor);
    }
    set_curswant_from_cursor(editor, state);
    state.visual_curswant = Some(usize::MAX);
}

fn same_word_class(a: CharClass, b: CharClass, big: bool) -> bool {
    if big {
        (a == CharClass::Whitespace) == (b == CharClass::Whitespace)
    } else {
        a == b
    }
}

fn move_word_forward(editor: &mut EditorState, state: &mut MotionState, count: usize, big: bool) {
    let (mut row, cur_char_col) = cursor_row_char_col(editor);
    let buf = editor.active_buffer();
    let num_lines = buf.len_lines().max(1);
    let mut cache = LineGraphemeCache::new();
    let mut g_col = cache.get(buf, row).char_col_to_grapheme(cur_char_col);

    for _ in 0..count {
        let next = step_word_forward(buf, num_lines, row, g_col, &mut cache, big);
        if next == (row, g_col) {
            break;
        }
        (row, g_col) = next;
    }

    let char_col = cache.get(buf, row).grapheme_to_char_col(g_col, false);
    set_cursor_row_char_col(editor, row, char_col);
    set_curswant_from_cursor(editor, state);
}

fn move_word_back(editor: &mut EditorState, state: &mut MotionState, count: usize, big: bool) {
    let (mut row, cur_char_col) = cursor_row_char_col(editor);
    let buf = editor.active_buffer();
    let (r, g) = run_step_word_back(buf, row, cur_char_col, count, big);
    row = r;
    let char_col = LineGraphemes::for_line(buf, row).grapheme_to_char_col(g, false);
    set_cursor_row_char_col(editor, row, char_col);
    set_curswant_from_cursor(editor, state);
}

fn move_word_end(editor: &mut EditorState, state: &mut MotionState, count: usize, big: bool) {
    let (row, cur_char_col) = cursor_row_char_col(editor);
    let buf = editor.active_buffer();
    let (r, g) = run_step_word_end(buf, row, cur_char_col, count, big);
    let char_col = LineGraphemes::for_line(buf, r).grapheme_to_char_col(g, false);
    set_cursor_row_char_col(editor, r, char_col);
    set_curswant_from_cursor(editor, state);
}

fn move_word_end_back(editor: &mut EditorState, state: &mut MotionState, count: usize, big: bool) {
    let (row, cur_char_col) = cursor_row_char_col(editor);
    let buf = editor.active_buffer();
    let (r, g) = run_step_word_end_back(buf, row, cur_char_col, count, big);
    let char_col = LineGraphemes::for_line(buf, r).grapheme_to_char_col(g, false);
    set_cursor_row_char_col(editor, r, char_col);
    set_curswant_from_cursor(editor, state);
}

fn run_step_word_back(
    buf: &Buffer,
    mut row: usize,
    cur_char_col: usize,
    count: usize,
    big: bool,
) -> (usize, usize) {
    let mut cache = LineGraphemeCache::new();
    let mut g_col = cache.get(buf, row).char_col_to_grapheme(cur_char_col);
    for _ in 0..count {
        let next = step_word_back(buf, row, g_col, &mut cache, big);
        if next == (row, g_col) {
            break;
        }
        (row, g_col) = next;
    }
    (row, g_col)
}

fn run_step_word_end(
    buf: &Buffer,
    mut row: usize,
    cur_char_col: usize,
    count: usize,
    big: bool,
) -> (usize, usize) {
    let num_lines = buf.len_lines().max(1);
    let mut cache = LineGraphemeCache::new();
    let mut g_col = cache.get(buf, row).char_col_to_grapheme(cur_char_col);
    for _ in 0..count {
        let next = step_word_end(buf, num_lines, row, g_col, &mut cache, big);
        if next == (row, g_col) {
            break;
        }
        (row, g_col) = next;
    }
    (row, g_col)
}

fn run_step_word_end_back(
    buf: &Buffer,
    mut row: usize,
    cur_char_col: usize,
    count: usize,
    big: bool,
) -> (usize, usize) {
    let mut cache = LineGraphemeCache::new();
    let mut g_col = cache.get(buf, row).char_col_to_grapheme(cur_char_col);
    for _ in 0..count {
        let next = step_word_end_back(buf, row, g_col, &mut cache, big);
        if next == (row, g_col) {
            break;
        }
        (row, g_col) = next;
    }
    (row, g_col)
}

fn step_word_forward(
    buf: &Buffer,
    num_lines: usize,
    row: usize,
    g_col: usize,
    cache: &mut LineGraphemeCache,
    big: bool,
) -> (usize, usize) {
    let line = cache.get(buf, row);
    let len = line.len();

    if len == 0 {
        if row + 1 >= num_lines {
            return (row, 0);
        }
        return advance_to_next_line_word(buf, num_lines, row + 1, cache);
    }

    let mut g = g_col.min(len - 1);
    let c0 = line.class_at(g);
    if c0 != CharClass::Whitespace {
        while g < len && same_word_class(line.class_at(g), c0, big) {
            g += 1;
        }
    }
    while g < len && line.class_at(g) == CharClass::Whitespace {
        g += 1;
    }

    if g < len {
        return (row, g);
    }

    if row + 1 >= num_lines {
        return (row, len - 1);
    }

    advance_to_next_line_word(buf, num_lines, row + 1, cache)
}

fn advance_to_next_line_word(
    buf: &Buffer,
    num_lines: usize,
    mut r: usize,
    cache: &mut LineGraphemeCache,
) -> (usize, usize) {
    loop {
        let line = cache.get(buf, r);
        let len = line.len();
        if len == 0 {
            return (r, 0);
        }
        let mut g = 0usize;
        while g < len && line.class_at(g) == CharClass::Whitespace {
            g += 1;
        }
        if g < len {
            return (r, g);
        }
        if r + 1 >= num_lines {
            return (r, len - 1);
        }
        r += 1;
    }
}

fn step_word_back(
    buf: &Buffer,
    row: usize,
    g_col: usize,
    cache: &mut LineGraphemeCache,
    big: bool,
) -> (usize, usize) {
    let mut r = row;
    let line_len = cache.get(buf, r).len();
    let mut g = g_col.min(line_len.saturating_sub(1));

    if g > 0 {
        g -= 1;
    } else {
        if r == 0 {
            return (0, 0);
        }
        r -= 1;
        let prev_len = cache.get(buf, r).len();
        if prev_len == 0 {
            return (r, 0);
        }
        g = prev_len - 1;
    }

    loop {
        let line = cache.get(buf, r);
        while g > 0 && line.class_at(g) == CharClass::Whitespace {
            g -= 1;
        }
        if line.class_at(g) != CharClass::Whitespace {
            break;
        }
        if r == 0 {
            return (0, 0);
        }
        r -= 1;
        let prev_len = cache.get(buf, r).len();
        if prev_len == 0 {
            return (r, 0);
        }
        g = prev_len - 1;
    }

    let line = cache.get(buf, r);
    let c0 = line.class_at(g);
    while g > 0 && same_word_class(line.class_at(g - 1), c0, big) {
        g -= 1;
    }
    (r, g)
}

fn step_word_end(
    buf: &Buffer,
    num_lines: usize,
    row: usize,
    g_col: usize,
    cache: &mut LineGraphemeCache,
    big: bool,
) -> (usize, usize) {
    let mut r = row;
    let first_len = cache.get(buf, r).len();
    let mut g = g_col.min(first_len.saturating_sub(1));

    if first_len == 0 || g + 1 >= first_len {
        if r + 1 >= num_lines {
            return (r, first_len.saturating_sub(1));
        }
        r += 1;
        g = 0;
    } else {
        g += 1;
    }

    loop {
        let line = cache.get(buf, r);
        let len = line.len();
        while g < len && line.class_at(g) == CharClass::Whitespace {
            g += 1;
        }
        if g < len {
            break;
        }
        if r + 1 >= num_lines {
            return (r, len.saturating_sub(1));
        }
        r += 1;
        g = 0;
    }

    let line = cache.get(buf, r);
    let len = line.len();
    let c0 = line.class_at(g);
    while g + 1 < len && same_word_class(line.class_at(g + 1), c0, big) {
        g += 1;
    }
    (r, g)
}

fn step_word_end_back(
    buf: &Buffer,
    row: usize,
    g_col: usize,
    cache: &mut LineGraphemeCache,
    big: bool,
) -> (usize, usize) {
    let mut r = row;
    let line = cache.get(buf, r);
    if line.is_empty() {
        if r == 0 {
            return (0, 0);
        }
        r -= 1;
        let prev_len = cache.get(buf, r).len();
        return step_to_prev_token_end(buf, r, prev_len.saturating_sub(1), cache);
    }

    let mut g = g_col.min(line.len() - 1);
    let c0 = line.class_at(g);
    if c0 != CharClass::Whitespace {
        while g > 0 && same_word_class(line.class_at(g - 1), c0, big) {
            g -= 1;
        }
    }

    // Now at start of current token (or on whitespace); step 1 grapheme back
    if g > 0 {
        g -= 1;
        step_to_prev_token_end(buf, r, g, cache)
    } else if r > 0 {
        r -= 1;
        let prev_len = cache.get(buf, r).len();
        if prev_len == 0 {
            return (r, 0);
        }
        step_to_prev_token_end(buf, r, prev_len - 1, cache)
    } else {
        (0, 0)
    }
}

fn step_to_prev_token_end(
    buf: &Buffer,
    mut r: usize,
    mut g: usize,
    cache: &mut LineGraphemeCache,
) -> (usize, usize) {
    loop {
        let line = cache.get(buf, r);
        if line.is_empty() {
            if r == 0 {
                return (0, 0);
            }
            r -= 1;
            let prev_len = cache.get(buf, r).len();
            g = prev_len.saturating_sub(1);
            continue;
        }
        while g > 0 && line.class_at(g) == CharClass::Whitespace {
            g -= 1;
        }
        if line.class_at(g) != CharClass::Whitespace {
            return (r, g);
        }
        if r == 0 {
            return (0, 0);
        }
        r -= 1;
        let prev_len = cache.get(buf, r).len();
        g = prev_len.saturating_sub(1);
    }
}

const fn invert_find_kind(kind: FindCharKind) -> FindCharKind {
    match kind {
        FindCharKind::Forward => FindCharKind::Backward,
        FindCharKind::Backward => FindCharKind::Forward,
        FindCharKind::TillForward => FindCharKind::TillBackward,
        FindCharKind::TillBackward => FindCharKind::TillForward,
    }
}

fn run_find_char(
    editor: &mut EditorState,
    state: &mut MotionState,
    kind: FindCharKind,
    ch: char,
    count: usize,
    is_repeat: bool,
) -> bool {
    let Some(target) = find_char_target(
        editor.active_buffer(),
        editor.cursor(),
        kind,
        ch,
        count,
        is_repeat,
    ) else {
        return false;
    };
    editor.set_cursor(target);
    set_curswant_from_cursor(editor, state);
    true
}

fn find_char_target(
    buf: &Buffer,
    cursor: CharIdx,
    kind: FindCharKind,
    ch: char,
    count: usize,
    is_repeat: bool,
) -> Option<CharIdx> {
    let (row, char_col) = char_idx_to_row_char_col(buf, cursor);
    let lg = LineGraphemes::for_line(buf, row);
    if lg.is_empty() {
        return None;
    }
    let cur_g = lg
        .char_col_to_grapheme(char_col)
        .min(lg.max_normal_grapheme());
    let mut target_buf = [0u8; 4];
    let target_str = ch.encode_utf8(&mut target_buf);

    let line_start = buf.rope().line_to_char(row);
    match kind {
        FindCharKind::Forward => {
            let mut rem = count;
            for g in (cur_g + 1)..lg.len() {
                if lg.grapheme_str(g) == target_str {
                    rem -= 1;
                    if rem == 0 {
                        return Some(CharIdx(line_start + lg.grapheme_char_start(g)));
                    }
                }
            }
            None
        }
        FindCharKind::Backward => {
            let mut rem = count;
            for g in (0..cur_g).rev() {
                if lg.grapheme_str(g) == target_str {
                    rem -= 1;
                    if rem == 0 {
                        return Some(CharIdx(line_start + lg.grapheme_char_start(g)));
                    }
                }
            }
            None
        }
        FindCharKind::TillForward => {
            let mut start_g = cur_g + 1;
            if is_repeat
                && count == 1
                && start_g < lg.len()
                && lg.grapheme_str(start_g) == target_str
            {
                start_g += 1;
            }
            let mut rem = count;
            for g in start_g..lg.len() {
                if lg.grapheme_str(g) == target_str {
                    rem -= 1;
                    if rem == 0 {
                        let dest_g = g.saturating_sub(1);
                        return Some(CharIdx(line_start + lg.grapheme_char_start(dest_g)));
                    }
                }
            }
            None
        }
        FindCharKind::TillBackward => {
            let mut end_g = cur_g;
            if is_repeat && count == 1 && end_g > 0 && lg.grapheme_str(end_g - 1) == target_str {
                end_g -= 1;
            }
            let mut rem = count;
            for g in (0..end_g).rev() {
                if lg.grapheme_str(g) == target_str {
                    rem -= 1;
                    if rem == 0 {
                        let dest_g = (g + 1).min(lg.max_normal_grapheme());
                        return Some(CharIdx(line_start + lg.grapheme_char_start(dest_g)));
                    }
                }
            }
            None
        }
    }
}

fn find_matching_bracket(buf: &Buffer, cursor: CharIdx) -> Option<CharIdx> {
    let (row, char_col) = char_idx_to_row_char_col(buf, cursor);
    let rope = buf.rope();
    let line_start = rope.line_to_char(row);
    let content_len = line_content_char_len(buf, row);

    let mut search_pos = None;
    for col in char_col..content_len {
        let ch = rope.char(line_start + col);
        if matches!(ch, '(' | ')' | '[' | ']' | '{' | '}') {
            search_pos = Some((line_start + col, ch));
            break;
        }
    }
    let (pos, ch) = search_pos?;
    let (partner, forward) = match ch {
        '(' => (')', true),
        '[' => (']', true),
        '{' => ('}', true),
        ')' => ('(', false),
        ']' => ('[', false),
        '}' => ('{', false),
        _ => return None,
    };

    let total_chars = rope.len_chars();
    let mut depth = 0usize;
    if forward {
        for idx in pos..total_chars {
            let c = rope.char(idx);
            if c == ch {
                depth += 1;
            } else if c == partner {
                depth -= 1;
                if depth == 0 {
                    return Some(CharIdx(idx));
                }
            }
        }
    } else {
        for idx in (0..=pos).rev() {
            let c = rope.char(idx);
            if c == ch {
                depth += 1;
            } else if c == partner {
                depth -= 1;
                if depth == 0 {
                    return Some(CharIdx(idx));
                }
            }
        }
    }
    None
}

fn step_paragraph(buf: &Buffer, cursor: CharIdx, count: usize, forward: bool) -> CharIdx {
    let total = buf.len_lines().max(1);
    let (mut row, _) = char_idx_to_row_char_col(buf, cursor);
    let rope = buf.rope();

    if forward {
        for _ in 0..count {
            if row + 1 >= total {
                let last_len = line_content_char_len(buf, total - 1);
                let lg = LineGraphemes::for_line(buf, total - 1);
                let c = if last_len == 0 {
                    0
                } else {
                    lg.grapheme_to_char_col(lg.max_normal_grapheme(), false)
                };
                return CharIdx(rope.line_to_char(total - 1) + c);
            }
            // Skip blank lines
            while row < total && is_paragraph_blank(buf, row) {
                row += 1;
            }
            // Skip non-blank lines
            while row < total && !is_paragraph_blank(buf, row) {
                row += 1;
            }
            if row >= total {
                let last = total - 1;
                let lg = LineGraphemes::for_line(buf, last);
                let c = lg.grapheme_to_char_col(lg.max_normal_grapheme(), false);
                return CharIdx(rope.line_to_char(last) + c);
            }
        }
        CharIdx(rope.line_to_char(row))
    } else {
        for _ in 0..count {
            if row == 0 {
                return CharIdx(0);
            }
            // If currently on a non-blank line, or moving off blank line
            row -= 1;
            while row > 0 && is_paragraph_blank(buf, row) {
                row -= 1;
            }
            if row == 0 && is_paragraph_blank(buf, 0) {
                return CharIdx(0);
            }
            while row > 0 && !is_paragraph_blank(buf, row - 1) {
                row -= 1;
            }
            if row > 0 && is_paragraph_blank(buf, row - 1) {
                row -= 1;
            }
        }
        CharIdx(rope.line_to_char(row))
    }
}

fn step_sentence(buf: &Buffer, cursor: CharIdx, count: usize, forward: bool) -> CharIdx {
    let chars: Vec<char> = buf.rope().chars().collect();
    if chars.is_empty() {
        return CharIdx(0);
    }
    let spans = compute_sentence_spans(&chars);
    if spans.is_empty() {
        return if forward {
            CharIdx(chars.len().saturating_sub(1))
        } else {
            CharIdx(0)
        };
    }
    let cur = cursor.0.min(chars.len() - 1);
    if forward {
        let mut target_idx = None;
        let mut rem = count;
        for &(s, _, _) in &spans {
            if s > cur {
                rem -= 1;
                if rem == 0 {
                    target_idx = Some(s);
                    break;
                }
            }
        }
        CharIdx(target_idx.unwrap_or(chars.len() - 1))
    } else {
        let mut target_idx = None;
        let mut rem = count;
        for &(s, _, _) in spans.iter().rev() {
            if s < cur {
                rem -= 1;
                if rem == 0 {
                    target_idx = Some(s);
                    break;
                }
            }
        }
        CharIdx(target_idx.unwrap_or(0))
    }
}

#[derive(Clone, Copy)]
enum WindowRelPos {
    Top(usize),
    Middle,
    Bottom(usize),
}

fn window_rel_row(editor: &EditorState, pos: WindowRelPos) -> usize {
    let win = editor.active_window();
    let dm = win.display_map();
    let rope = editor.active_buffer().rope();
    let total_vrows = dm.visual_line_count().max(1);
    let view_rows = usize::from(win.viewport().1).max(1);
    let top_v = win.top_visual_row.0.min(total_vrows - 1);
    let bottom_v = (top_v + view_rows - 1).min(total_vrows - 1);
    let target_v = match pos {
        WindowRelPos::Top(n) => (top_v + n.saturating_sub(1)).min(bottom_v),
        WindowRelPos::Middle => usize::midpoint(top_v, bottom_v),
        WindowRelPos::Bottom(n) => bottom_v.saturating_sub(n.saturating_sub(1)).max(top_v),
    };
    let bp = dm.visual_to_buffer(VisualRow(target_v), DisplayCol(0), rope);
    bp.row.0
}

fn move_window_relative(editor: &mut EditorState, state: &mut MotionState, pos: WindowRelPos) {
    let target_row = window_rel_row(editor, pos);
    let lg = LineGraphemes::for_line(editor.active_buffer(), target_row);
    let g = lg.first_non_blank_normal_grapheme();
    let c = lg.grapheme_to_char_col(g, false);
    set_cursor_row_char_col(editor, target_row, c);
    set_curswant_from_cursor(editor, state);
}

// --- Viewport Scrolling (<C-d>, <C-u>, <C-f>, <C-b>, <C-e>, <C-y>, zz, zt, zb) ---

pub(crate) fn scroll_half_page(
    editor: &mut EditorState,
    state: &mut MotionState,
    down: bool,
    count: Option<usize>,
) {
    let view_rows = usize::from(editor.active_window().viewport().1).max(1);
    let half = count.unwrap_or((view_rows / 2).max(1)).max(1);
    let delta = if down {
        half.cast_signed()
    } else {
        -half.cast_signed()
    };

    let cur_top = editor.active_window().top_visual_row.0;
    let total_vrows = editor
        .active_window()
        .display_map()
        .visual_line_count()
        .max(1);
    let new_top = (cur_top.cast_signed() + delta)
        .clamp(0, total_vrows.saturating_sub(1).cast_signed())
        .cast_unsigned();

    let (row, byte_col) = editor.cursor_row_byte_col();
    let rope = editor.active_buffer().rope().clone();
    let cur_vrow = editor
        .active_window()
        .display_map()
        .buffer_to_visual(row, byte_col, &rope)
        .row
        .0;
    let target_vrow = (cur_vrow.cast_signed() + delta)
        .clamp(0, total_vrows.saturating_sub(1).cast_signed())
        .cast_unsigned();
    let target_bp = editor.active_window().display_map().visual_to_buffer(
        VisualRow(target_vrow),
        DisplayCol(0),
        &rope,
    );

    let lg = LineGraphemes::for_line(editor.active_buffer(), target_bp.row.0);
    let g = lg.first_non_blank_normal_grapheme();
    let char_col = lg.grapheme_to_char_col(g, false);

    editor.set_active_top_visual_row(VisualRow(new_top));
    set_cursor_row_char_col(editor, target_bp.row.0, char_col);
    editor.set_active_top_visual_row(VisualRow(new_top));
    set_curswant_from_cursor(editor, state);
}

pub(crate) fn scroll_full_page(
    editor: &mut EditorState,
    state: &mut MotionState,
    down: bool,
    count: usize,
) {
    let view_rows = usize::from(editor.active_window().viewport().1).max(1);
    let step = view_rows
        .saturating_sub(2)
        .max(1)
        .saturating_mul(count.max(1));
    let cur_top = editor.active_window().top_visual_row.0;
    let total_vrows = editor
        .active_window()
        .display_map()
        .visual_line_count()
        .max(1);
    let new_top = if down {
        (cur_top + step).min(total_vrows - 1)
    } else {
        cur_top.saturating_sub(step)
    };
    let target_vrow = if down {
        new_top
    } else {
        (new_top + view_rows.saturating_sub(1)).min(total_vrows - 1)
    };
    let rope = editor.active_buffer().rope().clone();
    let bp = editor.active_window().display_map().visual_to_buffer(
        VisualRow(target_vrow),
        DisplayCol(0),
        &rope,
    );
    let lg = LineGraphemes::for_line(editor.active_buffer(), bp.row.0);
    let g = lg.first_non_blank_normal_grapheme();
    let char_col = lg.grapheme_to_char_col(g, false);
    set_cursor_row_char_col(editor, bp.row.0, char_col);
    editor.set_active_top_visual_row(VisualRow(new_top));
    set_curswant_from_cursor(editor, state);
}

pub(crate) fn scroll_lines(editor: &mut EditorState, state: &mut MotionState, delta: isize) {
    let new_top = editor.scroll_active_vertical(delta).0;
    let view_rows = usize::from(editor.active_window().viewport().1).max(1);
    let (row, byte_col) = editor.cursor_row_byte_col();
    let rope = editor.active_buffer().rope().clone();
    let cur_vrow = editor
        .active_window()
        .display_map()
        .buffer_to_visual(row, byte_col, &rope)
        .row
        .0;
    let bottom = new_top + view_rows - 1;
    if cur_vrow < new_top || cur_vrow > bottom {
        let clamped_v = cur_vrow.clamp(new_top, bottom);
        let bp = editor.active_window().display_map().visual_to_buffer(
            VisualRow(clamped_v),
            DisplayCol(0),
            &rope,
        );
        let tabstop = editor.active_window().options.tabstop;
        let lg = LineGraphemes::for_line(editor.active_buffer(), bp.row.0);
        let want_dcol = state.curswant.unwrap_or(0);
        let g = lg.display_col_to_grapheme(want_dcol, tabstop);
        let c = lg.grapheme_to_char_col(g, false);
        set_cursor_row_char_col(editor, bp.row.0, c);
        editor.set_active_top_visual_row(VisualRow(new_top));
    }
}

#[derive(Clone, Copy)]
pub(crate) enum AlignCursorRow {
    Center,
    Top,
    Bottom,
}

pub(crate) fn scroll_align_cursor(editor: &mut EditorState, align: AlignCursorRow) {
    let view_rows = usize::from(editor.active_window().viewport().1).max(1);
    let (row, byte_col) = editor.cursor_row_byte_col();
    let rope = editor.active_buffer().rope();
    let cur_vrow = editor
        .active_window()
        .display_map()
        .buffer_to_visual(row, byte_col, rope)
        .row
        .0;
    let target_top = match align {
        AlignCursorRow::Top => cur_vrow,
        AlignCursorRow::Center => cur_vrow.saturating_sub(view_rows / 2),
        AlignCursorRow::Bottom => cur_vrow.saturating_sub(view_rows.saturating_sub(1)),
    };
    editor.set_active_top_visual_row(VisualRow(target_top));
}
