//! The text of a choice dialog, as its rows show it.

use ruvi_core::overlays::{BLANK_PATTERN, DialogKind, DialogSnapshot};

use crate::ui::overlays::width;
use crate::ui::responsive::wrap_text as wrap;
use crate::ui::sanitize::sanitize_text;

/// What a [`DialogKind::Danger`] question says before its text.
pub(super) const DIALOG_DANGER: &str = "Can't be undone";

/// `paragraph` as it is drawn: a character that can't be seen is its code,
/// and any run of blanks is one space. Its width is the one on the screen, and
/// it begins a new row only where the last one is full.
pub(super) fn plain(paragraph: &str) -> String {
    let shown = sanitize_text(paragraph);
    let words = shown.split(|c: char| c.is_whitespace() || c == BLANK_PATTERN);
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    words.join(" ")
}

/// Before every row of a list, so that none looks like a paragraph.
const LIST_INDENT: &str = "  ";

/// Most spaces kept at the start of a list's row, as of a text under its item.
const MAX_OWN_INDENT: usize = 8;

/// The spaces that the list row `paragraph` starts with, as far as they are
/// shown in `room` columns.
fn own_indent(paragraph: &str, room: usize) -> usize {
    let spaces = paragraph.len() - paragraph.trim_start_matches(' ').len();
    spaces.min(MAX_OWN_INDENT).min(room / 2)
}

/// One line of the question.
pub(super) struct Line {
    pub(super) text: String,
    /// Part of [`DIALOG_DANGER`], which has the color of the title.
    pub(super) warns: bool,
}

/// Columns that `paragraph` needs to be on one row.
pub(super) fn widest(paragraph: &str) -> usize {
    width(LIST_INDENT) + own_indent(paragraph, usize::MAX) + width(&plain(paragraph))
}

/// The lines of the question, wrapped at `text_width`; an empty one
/// separates two paragraphs, and a list has none of its own.
pub(super) fn question(dialog: &DialogSnapshot, text_width: usize) -> Vec<Line> {
    let danger = (dialog.kind == DialogKind::Danger).then_some((DIALOG_DANGER, true, false));
    let body = dialog.body.iter().enumerate();
    let in_a_list = |at: usize| dialog.lists.iter().any(|list| list.contains(&at));
    let body = body.map(|(at, text)| (text.as_str(), false, in_a_list(at)));
    let mut lines = Vec::new();
    for (paragraph, warns, listed) in danger.into_iter().chain(body) {
        if listed {
            let room = text_width.saturating_sub(width(LIST_INDENT)).max(1);
            let indent = own_indent(paragraph, room);
            let rows = wrap(&plain(paragraph), room - indent).into_iter();
            lines.extend(rows.map(|row| Line {
                text: format!("{LIST_INDENT}{}{row}", " ".repeat(indent)),
                warns,
            }));
            continue;
        }
        if !lines.is_empty() {
            lines.push(Line {
                text: String::new(),
                warns: false,
            });
        }
        let wrapped = wrap(&plain(paragraph), text_width).into_iter();
        lines.extend(wrapped.map(|text| Line { text, warns }));
    }
    lines
}

#[cfg(test)]
#[path = "dialog_text_tests.rs"]
mod tests;
