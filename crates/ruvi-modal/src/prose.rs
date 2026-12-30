//! Sentences (`(`, `)`, `is`, `as`) and paragraphs (`{`, `}`, `ip`, `ap`), as
//! in Vim: an empty line ends a paragraph and is a sentence of its own.

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::CharIdx;
use ruvi_core::editor::EditorState;

use crate::motion_edges::range_as_moved;
use crate::motions::{
    MotionState, ResolvedRange, char_idx_to_row_char_col, clamp_cursor_to_normal_grapheme,
    is_line_all_vim_blank, line_content_char_len, linewise_range, set_curswant_from_cursor,
};

/// Moves the cursor to `target`. Returns `false` when there was nowhere to go.
pub(crate) fn jump_in_prose(
    editor: &mut EditorState,
    state: &mut MotionState,
    target: Option<CharIdx>,
) -> bool {
    let Some(target) = target else {
        return false;
    };
    editor.record_jump();
    editor.set_cursor(target);
    clamp_cursor_to_normal_grapheme(editor);
    set_curswant_from_cursor(editor, state);
    true
}

/// Where `count` paragraphs from `cursor` lead. The start and the end of the
/// file count as the last stop; `None` when there are fewer.
pub(crate) fn step_paragraph(
    buf: &Buffer,
    cursor: CharIdx,
    count: usize,
    forward: bool,
) -> Option<CharIdx> {
    let is_empty = |row: usize| line_content_char_len(buf, row) == 0;
    let last_row = buf.len_lines().max(1) - 1;
    let edge = if forward { last_row } else { 0 };
    let (mut row, _) = char_idx_to_row_char_col(buf, cursor);
    for left in (0..count).rev() {
        let mut in_text = !is_empty(row);
        loop {
            if row == edge {
                let stop = if forward { buf.text_end() } else { CharIdx(0) };
                return (left == 0).then_some(stop);
            }
            row = if forward { row + 1 } else { row - 1 };
            if in_text && is_empty(row) {
                break;
            }
            in_text |= !is_empty(row);
        }
    }
    Some(CharIdx(buf.rope().line_to_char(row)))
}

/// The last row of the lines with text, or without, that `row` is one of.
fn block_end(buf: &Buffer, row: usize) -> usize {
    let is_blank = |row: usize| is_line_all_vim_blank(buf, row);
    let kind = is_blank(row);
    (row..buf.len_lines().max(1))
        .take_while(|&row| is_blank(row) == kind)
        .last()
        .unwrap_or(row)
}

/// The last row of the `count` paragraphs after `row`, for a selection that
/// grows. `None` when the file ends before.
pub(crate) fn paragraph_after(
    buf: &Buffer,
    row: usize,
    count: usize,
    inner: bool,
) -> Option<usize> {
    let total = buf.len_lines().max(1);
    let mut end = row;
    for _ in 0..count {
        if end + 1 >= total {
            return None;
        }
        end = block_end(buf, end + 1);
        if !inner && end + 1 < total {
            end = block_end(buf, end + 1);
        }
    }
    Some(end)
}

/// `ip` and `ap`. Here a line with only blanks ends a paragraph too. `None`
/// when the file has fewer paragraphs than `count` asks for.
pub(crate) fn paragraph_object(
    inner: bool,
    count: usize,
    buf: &Buffer,
    cursor: CharIdx,
) -> Option<ResolvedRange> {
    let total = buf.len_lines().max(1);
    let is_blank = |row: usize| is_line_all_vim_blank(buf, row);
    let block_end = |row: usize| block_end(buf, row);
    let block_start = |row: usize| {
        let kind = is_blank(row);
        (0..=row)
            .rev()
            .take_while(|&row| is_blank(row) == kind)
            .last()
            .unwrap_or(row)
    };

    let (row, _) = char_idx_to_row_char_col(buf, cursor);
    let mut start = block_start(row);
    let mut end = block_end(row);
    let blocks = if inner { count } else { count * 2 };
    for block in 1..blocks {
        if end + 1 < total {
            end = block_end(end + 1);
        } else if !inner && block + 1 == blocks && !is_blank(row) {
            // No blank lines after the last paragraph: the ones before it.
            if start > 0 {
                start = block_start(start - 1);
            }
        } else {
            return None;
        }
    }
    Some(linewise_range(buf, start, end))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Sentence,
    /// Blanks after a sentence, or before the first one of a paragraph.
    Gap,
    EmptyLine,
}

/// A piece of the text, from `start` to `end` (exclusive), in chars.
#[derive(Clone, Copy, Debug)]
struct Piece {
    kind: Kind,
    start: usize,
    end: usize,
}

fn pieces(buf: &Buffer) -> Vec<Piece> {
    let chars: Vec<char> = buf.rope().slice(..buf.text_end().0).chars().collect();
    // The line break before an empty line, or before the end of the file.
    let ends_paragraph =
        |at: usize| chars[at] == '\n' && chars.get(at + 1).is_none_or(|&next| next == '\n');
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let start = at;
        let kind = if chars[at] == '\n' && (at == 0 || chars[at - 1] == '\n') {
            at += 1;
            Kind::EmptyLine
        } else if chars[at].is_whitespace() {
            while at < chars.len() && chars[at].is_whitespace() && !ends_paragraph(at) {
                at += 1;
            }
            Kind::Gap
        } else {
            at = sentence_end(&chars, at, ends_paragraph);
            Kind::Sentence
        };
        if at > start {
            let end = at;
            found.push(Piece { kind, start, end });
        }
        // The line break after a sentence is of neither piece.
        if kind != Kind::EmptyLine && chars.get(at) == Some(&'\n') {
            at += 1;
        }
    }
    found
}

/// Where the sentence at `at` ends: after `.`, `!` or `?`, and any closing
/// brackets and quotes, before a blank; or with its paragraph.
fn sentence_end(chars: &[char], mut at: usize, ends_paragraph: impl Fn(usize) -> bool) -> usize {
    while at < chars.len() && !ends_paragraph(at) {
        let ends = matches!(chars[at], '.' | '!' | '?');
        at += 1;
        if ends {
            let closing = |ch: &&char| matches!(ch, ')' | ']' | '"' | '\'');
            let after = at + chars[at..].iter().take_while(closing).count();
            if chars.get(after).is_none_or(|ch| ch.is_whitespace()) {
                return after;
            }
        }
    }
    at
}

/// Where `count` sentences from `cursor` lead. The start and the end of the
/// file count as the last stop; `None` when there are fewer.
pub(crate) fn step_sentence(
    buf: &Buffer,
    cursor: CharIdx,
    count: usize,
    forward: bool,
) -> Option<CharIdx> {
    let pieces = pieces(buf);
    // Of some empty lines together, only the one next to the text before (or
    // after, going back) is a stop.
    let is_stop = |at: usize| match pieces[at].kind {
        Kind::Sentence => true,
        Kind::Gap => false,
        Kind::EmptyLine => {
            let beside = if forward {
                at.checked_sub(1)
            } else {
                Some(at + 1)
            };
            beside
                .and_then(|beside| pieces.get(beside))
                .is_none_or(|piece| piece.kind != Kind::EmptyLine)
        }
    };
    let stops = (0..pieces.len())
        .filter(|&at| is_stop(at))
        .map(|at| pieces[at].start);
    let (mut stops, edge): (Vec<usize>, usize) = if forward {
        let after = stops.filter(|&stop| stop > cursor.0);
        (after.collect(), buf.text_end().0)
    } else {
        let before = stops.filter(|&stop| stop < cursor.0);
        (before.collect::<Vec<_>>().into_iter().rev().collect(), 0)
    };
    if stops.last() != Some(&edge) {
        stops.push(edge);
    }
    stops.get(count - 1).copied().map(CharIdx)
}

/// `is` and `as`. `None` when the file has fewer sentences than `count` asks
/// for.
pub(crate) fn sentence_object(
    inner: bool,
    count: usize,
    buf: &Buffer,
    cursor: CharIdx,
) -> Option<ResolvedRange> {
    let pieces = pieces(buf);
    let first = pieces.iter().position(|piece| cursor.0 < piece.end)?;
    if inner {
        let last = pieces.get(first + count - 1)?;
        return range_as_moved(buf, CharIdx(pieces[first].start), CharIdx(last.end), false);
    }
    let is_gap = |at: usize| pieces.get(at).is_some_and(|piece| piece.kind == Kind::Gap);
    // The next sentence starts on the line below: the break is what is between.
    let goes_on = |at: usize| {
        pieces
            .get(at)
            .is_some_and(|piece| piece.kind == Kind::Sentence)
    };
    let mut sentences = (first..pieces.len()).filter(|&at| pieces[at].kind == Kind::Sentence);
    let mut last = sentences.nth(count - 1)?;
    let mut start = first;
    if pieces[first].kind == Kind::Sentence {
        if is_gap(last + 1) {
            last += 1;
        } else if first > 0 && is_gap(first - 1) && !goes_on(last + 1) {
            start -= 1;
        }
    }
    let (start, end) = (pieces[start].start, pieces[last].end);
    range_as_moved(buf, CharIdx(start), CharIdx(end), false)
}

/// Where the `count` sentences after `cursor` end, for a selection that grows.
/// `None` when the file ends before.
pub(crate) fn sentences_after(
    buf: &Buffer,
    cursor: CharIdx,
    count: usize,
    inner: bool,
) -> Option<CharIdx> {
    let pieces = pieces(buf);
    let mut next = pieces.iter().position(|piece| cursor.0 + 1 < piece.end)?;
    for left in (0..count).rev() {
        let kind = pieces.get(next)?.kind;
        // With `as`, a sentence and the blanks after it, or the other way round.
        let pair = pieces.get(next + 1).map(|piece| piece.kind);
        let takes_two = matches!(
            (kind, pair),
            (Kind::Sentence, Some(Kind::Gap)) | (Kind::Gap, Some(Kind::Sentence))
        );
        next += usize::from(!inner && takes_two);
        next += usize::from(left > 0);
    }
    Some(CharIdx(pieces.get(next)?.end))
}
