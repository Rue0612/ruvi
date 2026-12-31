//! The words that `iw`, `aw`, `iW` and `aW` select.

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::CharIdx;

use crate::motions::{
    CharClass, LineGraphemes, RangeShape, ResolvedRange, char_idx_to_row_char_col, same_word_class,
};

/// The end of the run of letters of one kind that `at` is in, exclusive.
fn run_end(letters: &LineGraphemes, at: usize, big: bool) -> usize {
    let class = letters.class_at(at);
    (at..letters.len())
        .take_while(|&at| same_word_class(letters.class_at(at), class, big))
        .last()
        .map_or(at, |last| last + 1)
}

/// Where that run starts.
fn run_start(letters: &LineGraphemes, at: usize, big: bool) -> usize {
    let class = letters.class_at(at);
    (0..=at)
        .rev()
        .take_while(|&at| same_word_class(letters.class_at(at), class, big))
        .last()
        .unwrap_or(at)
}

fn is_blank(letters: &LineGraphemes, at: usize) -> bool {
    at < letters.len() && letters.class_at(at) == CharClass::Whitespace
}

/// `iw` and `aw`. `None` on an empty line, or when the file has fewer words
/// than `count` asks for.
pub(crate) fn word_object(
    inner: bool,
    count: usize,
    big: bool,
    buf: &Buffer,
    cursor: CharIdx,
) -> Option<ResolvedRange> {
    let (row, col) = char_idx_to_row_char_col(buf, cursor);
    let letters = LineGraphemes::for_line(buf, row);
    if letters.is_empty() {
        return None;
    }
    let at = letters
        .char_col_to_grapheme(col)
        .min(letters.max_normal_grapheme());
    let class = letters.class_at(at);
    let mut start = run_start(&letters, at, big);
    let mut end = run_end(&letters, at, big);
    // `aw` takes the blanks after the word, or the word after the blanks.
    if !inner && end < letters.len() && (is_blank(&letters, end) || is_blank(&letters, at)) {
        end = run_end(&letters, end, big);
    }
    let line_start = buf.rope().line_to_char(row);
    let mut end = CharIdx(line_start + letters.grapheme_char_end(end - 1));
    if count > 1 {
        end = words_after(buf, CharIdx(end.0 - 1), count - 1, inner, big)?;
    }
    let (end_row, end_col) = char_idx_to_row_char_col(buf, CharIdx(end.0 - 1));
    let last = LineGraphemes::for_line(buf, end_row);
    let ends_in_blank = !last.is_empty() && is_blank(&last, last.char_col_to_grapheme(end_col));
    // No blanks after the last word: the ones before the first.
    if !inner && class != CharClass::Whitespace && !ends_in_blank {
        while start > 0 && is_blank(&letters, start - 1) {
            start -= 1;
        }
    }
    Some(ResolvedRange {
        start: CharIdx(line_start + letters.grapheme_char_start(start)),
        end,
        start_row: row,
        end_row,
        shape: RangeShape::Charwise,
    })
}

/// Where the `count` words after the letter at `cursor` end. A line's end
/// counts as blanks. `None` when the file ends before.
pub(crate) fn words_after(
    buf: &Buffer,
    cursor: CharIdx,
    count: usize,
    inner: bool,
    big: bool,
) -> Option<CharIdx> {
    let total = buf.len_lines().max(1);
    let (mut row, col) = char_idx_to_row_char_col(buf, cursor);
    let mut letters = LineGraphemes::for_line(buf, row);
    let mut at = letters.char_col_to_grapheme(col) + 1;
    // From a selected line break, the next line follows as if on the same one.
    if at > letters.len() && !letters.is_empty() && row + 1 < total {
        row += 1;
        letters = LineGraphemes::for_line(buf, row);
        at = 0;
    }
    for _ in 0..count {
        let mut after_blanks = false;
        loop {
            if at < letters.len() {
                if inner || !is_blank(&letters, at) {
                    break;
                }
                at = run_end(&letters, at, big);
                after_blanks = true;
                continue;
            }
            row += 1;
            if row >= total {
                return None;
            }
            letters = LineGraphemes::for_line(buf, row);
            at = 0;
            after_blanks = true;
            // An empty line is a word of its own for `iw`.
            if inner && letters.is_empty() {
                break;
            }
        }
        if letters.is_empty() {
            continue;
        }
        at = run_end(&letters, at, big);
        if !inner && !after_blanks && is_blank(&letters, at) {
            at = run_end(&letters, at, big);
        }
    }
    let line_start = buf.rope().line_to_char(row);
    Some(CharIdx(if letters.is_empty() {
        line_start + 1
    } else {
        line_start + letters.grapheme_char_end(at - 1)
    }))
}

/// Where the `count` words before the letter at `cursor` start, for a
/// selection that grows backwards. `None` when the file starts after.
pub(crate) fn words_before(
    buf: &Buffer,
    cursor: CharIdx,
    count: usize,
    inner: bool,
    big: bool,
) -> Option<CharIdx> {
    let (mut row, col) = char_idx_to_row_char_col(buf, cursor);
    let mut letters = LineGraphemes::for_line(buf, row);
    // The letters before this one are still to be taken.
    let mut at = letters.char_col_to_grapheme(col);
    for _ in 0..count {
        // `aw` takes the blanks and the word before them, or the word and
        // the blanks before it.
        let runs = if inner { 1 } else { 2 };
        let mut started_blank = false;
        for run in 0..runs {
            if at == 0 {
                // The line's start counts as blanks.
                if run > 0 && !started_blank {
                    break;
                }
                row = row.checked_sub(1)?;
                letters = LineGraphemes::for_line(buf, row);
                at = letters.len();
                if at == 0 {
                    break;
                }
            }
            let blank = is_blank(&letters, at - 1);
            if run > 0 && !started_blank && !blank {
                break;
            }
            started_blank = blank;
            at = run_start(&letters, at - 1, big);
        }
    }
    let line_start = buf.rope().line_to_char(row);
    Some(CharIdx(
        line_start
            + if letters.is_empty() {
                0
            } else {
                letters.grapheme_char_start(at)
            },
    ))
}
