//! A map of cards seen from afar: narrower cards, so that more of them fit,
//! each with only what matters most.

use super::super::card::{FlowBorder, FlowCardState, FlowSpan};
use super::{MapBox, wrap_text};
use crate::flow::FlowStyle;
use unicode_width::UnicodeWidthStr;

/// Columns of cards that share the view from afar.
pub(super) const COLUMNS: usize = 5;
/// Empty columns between two cards.
pub(super) const COLUMN_GAP: usize = 2;
/// The widest and narrowest a card gets.
pub(super) const WIDTHS: (usize, usize) = (16, 24);

/// Columns of a bordered card beside its text: the border and one empty
/// column on each side.
const FRAME: usize = 4;

/// Makes `b` a card seen from afar. It keeps its size.
pub(super) fn shorten(b: &mut MapBox) {
    let Some(card) = &mut b.card else {
        return;
    };
    if card.border == FlowBorder::None {
        // Its name beside what it is doing leaves no room for its kind.
        card.label.clear();
        return;
    }
    let room = b.width.saturating_sub(FRAME);
    if card.border == FlowBorder::Folder {
        // Its status shares the row of its name, which matters more.
        let taken = |s: &FlowSpan| s.text.as_str().width() + 1;
        if b.title.as_str().width() + card.status.as_ref().map_or(0, taken) > room {
            card.status = None;
        }
    }
    let one_row = wrap_text(&b.title, room).len() < 2;
    let count = card.lines.len();
    if count < 2 && one_row {
        return;
    }
    let mut lines = vec![Vec::new()];
    lines.extend(most_important(card, count.saturating_sub(1)));
    lines.resize(count, Vec::new());
    for line in &mut lines {
        if let Some(bar) = line.iter().find(|span| span.progress.is_some()) {
            *line = vec![FlowSpan {
                text: String::new(),
                ..bar.clone()
            }];
        }
    }
    card.lines = lines;
}

/// `room` of the card's lines, in their order. Those that need the user are
/// kept before the others.
fn most_important(card: &FlowCardState, room: usize) -> Vec<Vec<FlowSpan>> {
    let calls = |line: &[FlowSpan]| {
        let mut styles = line.iter().map(|span| span.style);
        styles.any(|style| matches!(style, FlowStyle::Warn | FlowStyle::Risk))
    };
    let lines = card.lines.iter().filter(|line| !line.is_empty());
    let mut order: Vec<_> = lines.enumerate().collect();
    order.sort_by_key(|(_, line)| !calls(line));
    order.truncate(room);
    order.sort_by_key(|(at, _)| *at);
    order.into_iter().map(|(_, line)| line.clone()).collect()
}

#[cfg(test)]
#[path = "afar_tests.rs"]
mod tests;
