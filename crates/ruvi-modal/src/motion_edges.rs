//! What an operator does when its motion meets an edge: the first or last line
//! of the file, the start of a line, or nothing to move over. As in Vim
//! (`:help o_v`, `:help exclusive-linewise`, `:help d-special`).

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::CharIdx;
use ruvi_core::editor::EditorState;

use crate::actions::{MotionKind, OperatorKind};
use crate::motions::{
    LineGraphemes, RangeShape, ResolvedRange, char_idx_to_row_char_col, cursor_row_char_col,
    is_vim_blank, line_content_char_len, linewise_range, run_step_word_back,
    run_step_word_end_back, step_rows_over_folds,
};

/// Whether `motion` can't start from the cursor, so nothing happens: up from
/// the first line, down from the last, or back past the start of the file.
pub(crate) fn motion_fails(editor: &EditorState, motion: MotionKind, count: usize) -> bool {
    let buf = editor.active_buffer();
    let (row, col) = cursor_row_char_col(editor);
    let stays = |delta: isize| {
        let last_row = buf.len_lines().max(1) - 1;
        step_rows_over_folds(editor, row, delta, last_row) == row
    };
    // The last step starts at the start of the file. A word that the step
    // before ended in is still a word to go back to; an empty line isn't.
    let from_the_top = |before: (usize, usize)| {
        before == (0, 0) && (count == 1 || line_content_char_len(buf, 0) == 0)
    };
    match motion {
        MotionKind::Down | MotionKind::FirstNonBlankDown => stays(count.cast_signed()),
        MotionKind::Up | MotionKind::FirstNonBlankUp => stays(-count.cast_signed()),
        MotionKind::FirstNonBlankLine => count > 1 && stays((count - 1).cast_signed()),
        MotionKind::WordBack | MotionKind::BigWordBack => {
            let big = motion == MotionKind::BigWordBack;
            from_the_top(run_step_word_back(buf, row, col, count - 1, big))
        }
        MotionKind::WordEndBack | MotionKind::BigWordEndBack => {
            let big = motion == MotionKind::BigWordEndBack;
            from_the_top(run_step_word_end_back(buf, row, col, count - 1, big))
        }
        _ => false,
    }
}

/// The range of `motion` when it is allowed but moves over nothing, such as
/// `c0` at the start of a line: `c` still writes there, and `>` still shifts
/// the line. `None` for the operators that then do nothing.
pub(crate) fn motionless_range(
    editor: &EditorState,
    motion: MotionKind,
    count: usize,
    op: &OperatorKind,
) -> Option<ResolvedRange> {
    let cursor = editor.cursor();
    let allowed = match motion {
        MotionKind::LineStart
        | MotionKind::FirstNonBlank
        | MotionKind::ScreenCol
        | MotionKind::VisualLineStart
        | MotionKind::VisualFirstNonBlank
        | MotionKind::Left
        | MotionKind::Right
        | MotionKind::BackspaceBackward
        | MotionKind::SpaceForward
        | MotionKind::WordForward
        | MotionKind::BigWordForward
        | MotionKind::LineLastNonBlank => true,
        MotionKind::SentenceBack | MotionKind::ParagraphBack => count <= 1 && cursor.0 == 0,
        _ => false,
    };
    if !allowed {
        return None;
    }
    let (row, _) = cursor_row_char_col(editor);
    match op {
        OperatorKind::Change => Some(ResolvedRange {
            start: cursor,
            end: cursor,
            start_row: row,
            end_row: row,
            shape: RangeShape::Charwise,
        }),
        OperatorKind::Indent | OperatorKind::Dedent => {
            Some(linewise_range(editor.active_buffer(), row, row))
        }
        _ => None,
    }
}

/// The range between `orig` and `dest`, in any order. An exclusive motion that
/// ends at the start of a line stops at the end of the line before; when
/// nothing is before its start either, it takes whole lines.
pub(crate) fn charwise_range(
    buf: &Buffer,
    orig: CharIdx,
    dest: CharIdx,
    inclusive: bool,
) -> Option<ResolvedRange> {
    let (start, end) = (orig.min(dest), orig.max(dest));
    let (start_row, start_col) = char_idx_to_row_char_col(buf, start);
    let (end_row, end_col) = char_idx_to_row_char_col(buf, end);
    if inclusive || end_col > 0 || end_row == start_row {
        return range_as_moved(buf, orig, dest, inclusive);
    }
    let last = end_row - 1;
    if only_blanks(buf, start_row, 0, start_col) {
        return Some(linewise_range(buf, start_row, last));
    }
    let end = buf.rope().line_to_char(last) + line_content_char_len(buf, last);
    range_as_moved(buf, start, CharIdx(end), false)
}

/// Like [`charwise_range`], but keeps a line break at the end.
pub(crate) fn range_as_moved(
    buf: &Buffer,
    orig: CharIdx,
    dest: CharIdx,
    inclusive: bool,
) -> Option<ResolvedRange> {
    let (start, mut end) = (orig.min(dest), orig.max(dest));
    if inclusive {
        let (row, col) = char_idx_to_row_char_col(buf, end);
        let line = LineGraphemes::for_line(buf, row);
        if !line.is_empty() {
            let last = line
                .char_col_to_grapheme(col)
                .min(line.max_normal_grapheme());
            end = CharIdx(buf.rope().line_to_char(row) + line.grapheme_char_end(last));
        }
    }
    if end <= start {
        return None;
    }
    let (start_row, _) = char_idx_to_row_char_col(buf, start);
    let (end_row, _) = char_idx_to_row_char_col(buf, CharIdx(end.0 - 1));
    Some(ResolvedRange {
        start,
        end,
        start_row,
        end_row,
        shape: RangeShape::Charwise,
    })
}

/// What `d` removes for `range`: whole lines, when it covers more than one
/// line and only blanks are around it.
pub(crate) fn deleted_range(buf: &Buffer, range: ResolvedRange) -> ResolvedRange {
    let (start_row, start_col) = char_idx_to_row_char_col(buf, range.start);
    let (end_row, end_col) = char_idx_to_row_char_col(buf, range.end);
    if range.shape == RangeShape::Charwise
        && end_row > start_row
        && only_blanks(buf, start_row, 0, start_col)
        && only_blanks(buf, end_row, end_col, line_content_char_len(buf, end_row))
    {
        return linewise_range(buf, start_row, end_row);
    }
    range
}

fn only_blanks(buf: &Buffer, row: usize, from: usize, to: usize) -> bool {
    let line = buf.rope().line(row);
    line.chars().take(to).skip(from).all(is_vim_blank)
}
