//! What `is` and `as` select, as Neovim does. They go by the starts of the
//! sentences, one step to the end of a sentence and one over the blanks after
//! it, which may be none.

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::CharIdx;

use crate::motion_edges::{charwise_range, range_as_moved};
use crate::motions::{RangeShape, ResolvedRange, char_idx_to_row_char_col};
use crate::prose::{Piece, pieces, step_over};

/// The text as a cursor walks it: over the letters and the empty lines, and
/// last to the end.
struct Walk {
    chars: Vec<char>,
    pieces: Vec<Piece>,
}

/// What a `is` or `as` in Visual mode leaves selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sentences {
    /// These, and nothing of what was selected.
    New(CharIdx, CharIdx),
    /// The other end stays, and the cursor goes here.
    Grown(CharIdx),
}

impl Walk {
    fn of(buf: &Buffer) -> Self {
        let mut chars: Vec<char> = buf.rope().slice(..buf.text_end().0).chars().collect();
        // An empty last line is a place, not what its line break ends.
        if chars.last() == Some(&'\n') {
            chars.pop();
        }
        Self {
            chars,
            pieces: pieces(buf),
        }
    }

    /// Whether the char at `at` ends a line that has letters: no place for a
    /// cursor.
    fn ends_letters(&self, at: usize) -> bool {
        self.chars.get(at) == Some(&'\n') && at > 0 && self.chars[at - 1] != '\n'
    }

    fn after(&self, at: usize) -> Option<usize> {
        let next = at + 1;
        let next = next + usize::from(self.ends_letters(next));
        (next <= self.chars.len()).then_some(next)
    }

    fn before(&self, at: usize) -> Option<usize> {
        let before = at.checked_sub(1)?;
        Some(before - usize::from(self.ends_letters(before)))
    }

    fn is_blank(&self, at: usize) -> bool {
        matches!(self.chars.get(at), Some(' ' | '\t'))
    }

    /// The start of the sentence after `at`, or before it.
    fn step(&self, at: usize, forward: bool) -> usize {
        let total = self.chars.len();
        step_over(&self.pieces, total, CharIdx(at), 1, forward).map_or(at, |to| to.0)
    }

    /// The first of the blanks right before `at`, or `at` itself.
    fn first_blank(&self, mut at: usize) -> usize {
        while let Some(before) = self.before(at).filter(|&before| self.is_blank(before)) {
            at = before;
        }
        at
    }

    /// Where `steps` more of them end: a sentence first when `at_sentence`,
    /// else blanks, then by turns.
    fn go_on(&self, mut at: usize, steps: usize, mut at_sentence: bool) -> usize {
        for left in (0..steps).rev() {
            at = self.step(at, true);
            if at_sentence {
                at = self.first_blank(at);
            }
            if left == 0 || at_sentence {
                at = self.before(at).unwrap_or(at);
            }
            at_sentence = !at_sentence;
        }
        at
    }

    /// The first and last place of the `count` sentences at `cursor`.
    fn object(&self, cursor: usize, count: usize, inner: bool) -> (usize, usize) {
        let next = self.step(cursor, true);
        let in_blanks = next != cursor && self.after_blanks(cursor) == next;
        let mut start = if in_blanks {
            self.first_blank(cursor)
        } else {
            self.step(next, false)
        };
        let from = if in_blanks { next } else { start };
        let steps = if inner {
            count - usize::from(in_blanks)
        } else {
            count * 2
        };
        let mut last = if steps > 0 {
            self.go_on(from, steps, true)
        } else {
            self.before(from).unwrap_or(from)
        };
        if !inner && in_blanks {
            // The blanks before are taken, so the ones after are not.
            last = self.first_blank(last);
            if self.is_blank(last) {
                last = self.before(last).unwrap_or(last);
            }
        } else if !inner && !self.is_blank(last) {
            start = self.first_blank(start);
        }
        (start, last)
    }

    /// `at`, or the place after the blanks it is in.
    fn after_blanks(&self, mut at: usize) -> usize {
        while self.is_blank(at) {
            let Some(next) = self.after(at) else {
                break;
            };
            at = next;
        }
        at
    }

    /// Where a selection that ends at `cursor` ends with `steps` more.
    fn grow_forward(&self, cursor: usize, steps: usize) -> usize {
        self.go_on_after(cursor, self.step(cursor, true), cursor, steps)
    }

    /// Where `steps` more end after the place `at`, with `next` as the start
    /// of the next sentence. In blanks, it goes on from `cursor`.
    fn go_on_after(&self, at: usize, next: usize, cursor: usize, steps: usize) -> usize {
        let Some(after) = self.after(at) else {
            return cursor;
        };
        if after == next {
            self.go_on(next, steps, true)
        } else if self.after_blanks(after) < next {
            self.go_on(self.step(next, false), steps, true)
        } else {
            self.go_on(cursor, steps, false)
        }
    }

    /// Where a selection that starts at `cursor` starts with `steps` more.
    fn grow_back(&self, cursor: usize, steps: usize, inner: bool) -> usize {
        let next = self.step(cursor, true);
        let mut at = next;
        let before = self.before(cursor).unwrap_or(cursor);
        let mut at_start = self.after_blanks(before) >= next;
        if !at_start {
            at = self.step(next, false);
            if at == cursor {
                at_start = true;
            } else {
                at = self.step(at, true);
            }
        }
        for _ in 0..steps {
            if at_start {
                at = self.first_blank(at);
            }
            if !at_start || (inner && !self.is_blank(at)) {
                at = self.step(at, false);
            }
            at_start = !at_start;
        }
        at
    }
}

/// `is` and `as` after an operator.
pub(crate) fn sentence_object(
    inner: bool,
    count: usize,
    buf: &Buffer,
    cursor: CharIdx,
) -> Option<ResolvedRange> {
    let walk = Walk::of(buf);
    let (start, last) = walk.object(cursor.0, count, inner);
    let range = match walk.after(last) {
        Some(end) if end < walk.chars.len() || walk.chars.last() == Some(&'\n') => {
            charwise_range(buf, CharIdx(start), CharIdx(end), false)
        }
        _ => range_as_moved(buf, CharIdx(start), CharIdx(last), true),
    };
    range.or_else(|| Some(empty_range(buf, CharIdx(start))))
}

/// Nothing, but the cursor goes to `at`.
fn empty_range(buf: &Buffer, at: CharIdx) -> ResolvedRange {
    let (row, _) = char_idx_to_row_char_col(buf, at);
    ResolvedRange {
        start: at,
        end: at,
        start_row: row,
        end_row: row,
        shape: RangeShape::Charwise,
    }
}

/// `is` and `as` in Visual mode, with a selection from `anchor` to `cursor`.
pub(crate) fn select_sentences(
    inner: bool,
    count: usize,
    buf: &Buffer,
    (anchor, cursor): (CharIdx, CharIdx),
) -> Sentences {
    let walk = Walk::of(buf);
    let (anchor, cursor) = (anchor.0, cursor.0);
    let steps = if inner { count } else { count * 2 };
    if cursor < anchor {
        return Sentences::Grown(CharIdx(walk.grow_back(cursor, steps, inner)));
    }
    if cursor == anchor {
        let (start, last) = walk.object(cursor, count, inner);
        return if start == last {
            // Not stuck on the one place that is selected already.
            let at = walk.after_blanks(cursor);
            Sentences::Grown(CharIdx(walk.go_on_after(at, start, start, steps)))
        } else {
            Sentences::New(CharIdx(start), CharIdx(last))
        };
    }
    Sentences::Grown(CharIdx(walk.grow_forward(cursor, steps)))
}
