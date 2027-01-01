//! The answers under a question in the chat: each key, then its answer, in as
//! many rows as the answer needs.

use super::layout::{ChatRowKind, LEAD_COLS, wrap};
use crate::overlays::DialogChoice;
use crate::visible_text::visible_width;

/// Cells between a key and its answer.
const KEY_GAP: usize = 2;
/// Fewest cells for an answer that takes more than one row. With less it is
/// letters under each other, which nobody reads.
const LEAST_COLS: usize = 8;

/// Cells from the start of a key to its answer, the same for all `choices`.
#[must_use]
pub fn answer_indent(choices: &[DialogChoice]) -> usize {
    let key = |c: &DialogChoice| c.shortcut.map_or(0, |s| visible_width(&s.to_string()));
    choices.iter().map(key).max().unwrap_or(0) + KEY_GAP
}

/// Cells for the answers of `choices` in a chat `width` cells wide.
fn answer_cols(choices: &[DialogChoice], width: u16) -> usize {
    usize::from(width.saturating_sub(LEAD_COLS)).saturating_sub(answer_indent(choices))
}

/// Whether a chat `width` cells wide has room to read every answer.
#[must_use]
pub fn answers_fit(choices: &[DialogChoice], width: u16) -> bool {
    let cols = answer_cols(choices, width);
    cols >= LEAST_COLS || choices.iter().all(|c| visible_width(&c.label) <= cols)
}

/// The rows of `choices` in a chat `width` cells wide.
pub(super) fn answer_rows(
    choices: &[DialogChoice],
    width: u16,
) -> impl Iterator<Item = ChatRowKind> {
    let cols = answer_cols(choices, width).max(1);
    choices.iter().enumerate().flat_map(move |(index, choice)| {
        let pieces = wrap(&choice.label, cols).into_iter().enumerate();
        pieces.map(move |(piece, (start, end))| ChatRowKind::Answer {
            index,
            first: piece == 0,
            start,
            end,
        })
    })
}

#[cfg(test)]
#[path = "answers_tests.rs"]
mod tests;
