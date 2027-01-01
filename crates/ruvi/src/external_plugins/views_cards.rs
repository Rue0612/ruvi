//! Lines of a list that are one card (`cards`, decision 0142): the cursor
//! takes the card whole and goes from one to the next.

use std::collections::BTreeSet;

use ruvi_protocols::plugin::{View, ViewCard};

use super::super::views_draw::{RowIndex, row_index, scroll_for_span, shown_scroll};
use super::OpenView;

/// Checks the cards of `view`: in rising order, each with its own name, and
/// the only choices of a list.
pub(super) fn check(view: &View) -> Result<(), String> {
    if view.cards.is_empty() {
        return Ok(());
    }
    if !view.list {
        return Err("`cards` need a view with `list`".to_owned());
    }
    for (name, used) in [
        ("selectable", view.selectable.is_some()),
        ("field", view.field.is_some()),
        ("copy", view.copy.is_some()),
    ] {
        if used {
            return Err(format!("a view with `cards` can't have `{name}`"));
        }
    }
    let mut next = 0;
    let mut ids = BTreeSet::new();
    for ViewCard {
        id, first, last, ..
    } in &view.cards
    {
        if *first < next || last < first {
            return Err("`cards` must have their lines in rising order".to_owned());
        }
        if *last >= view.lines.len() {
            return Err(format!("the card `{id}` ends after the last of the lines"));
        }
        if !ids.insert(id) {
            return Err(format!("more than one card is `{id}`"));
        }
        next = last + 1;
    }
    Ok(())
}

/// Where the cursor of `old` is in `new`: on the same card when that is still
/// there, or else on the same line.
pub(super) fn followed(old: &View, cursor: usize, new: &View) -> usize {
    let same = |card: &ViewCard| new.cards.iter().find(|c| c.id == card.id);
    old.card_at(cursor)
        .and_then(same)
        .map_or(cursor, |card| card.first)
}

/// `(first_row, height)` of `card`.
pub(super) fn rows_of(card: &ViewCard, index: &RowIndex) -> (usize, usize) {
    let start = index.span(card.first).0;
    let (last, height) = index.span(card.last);
    (start, last + height - start)
}

/// `(first_row, height)` of the choice on line `cursor`: its card or itself.
pub(in crate::external_plugins) fn chosen_rows(
    view: &View,
    index: &RowIndex,
    cursor: usize,
) -> (usize, usize) {
    view.card_at(cursor)
        .map_or_else(|| index.span(cursor), |card| rows_of(card, index))
}

/// The scroll that shows the card on `height` rows from `start`: all of it, or
/// else, in a window of `rows` rows that it doesn't fit in, the part that
/// `scroll` shows.
pub(in crate::external_plugins) fn scroll_for_card(
    scroll: usize,
    (start, height): (usize, usize),
    total: usize,
    rows: usize,
) -> usize {
    let end = start + height;
    if height <= rows {
        scroll_for_span(scroll, start, height, total, rows)
    } else if scroll >= end {
        end - rows
    } else if scroll + rows <= start {
        start
    } else {
        scroll.min(total.saturating_sub(rows))
    }
}

impl OpenView {
    /// Moves `delta` rows from the chosen card, and at least to the next one.
    /// A card that doesn't fit in the window scrolls to its end first.
    pub(super) fn move_card(&mut self, delta: isize, rows: usize, cols: usize) {
        let mut wrapped = self.wrapped.borrow_mut();
        let index = row_index(&mut wrapped, &self.view, cols);
        let total = index.total();
        let (by, down) = (delta.unsigned_abs(), delta > 0);
        let mut scroll = shown_scroll(self.shown(), index, self.scroll, rows);
        let (mut start, mut height) = chosen_rows(&self.view, index, self.cursor);
        let hidden = match (height > rows, down) {
            (false, _) => 0,
            (true, true) => (start + height).saturating_sub(scroll + rows),
            (true, false) => scroll.saturating_sub(start),
        };
        let to_the_end = by >= total;
        if hidden > 0 && !to_the_end {
            self.scroll =
                scroll.saturating_add_signed(delta.signum() * by.min(hidden).cast_signed());
            return;
        }
        let next = next_card(&self.view, index, (self.cursor, start), delta);
        if let Some(card) = next {
            self.cursor = card.first;
            (start, height) = rows_of(card, index);
            scroll = match (height > rows, down) {
                (false, _) => scroll_for_span(scroll, start, height, total, rows),
                (true, true) => start,
                (true, false) => start + height - rows,
            };
        }
        if next.is_none() || to_the_end {
            // What is over the first card or under the last one, with the card
            // still on the screen.
            let tall = height > rows;
            scroll = if down {
                let most = if tall { start + height - 1 } else { start };
                scroll.saturating_add(by).min(most)
            } else {
                let least = if tall { start + 1 } else { start + height };
                scroll.saturating_sub(by).max(least.saturating_sub(rows))
            };
        }
        self.scroll = scroll.min(total.saturating_sub(rows));
    }
}

/// The farthest card from the one on line `cursor`, which starts on row
/// `start`, that is not more than `delta` rows away, or else the next one.
fn next_card<'a>(
    view: &'a View,
    index: &RowIndex,
    (cursor, start): (usize, usize),
    delta: isize,
) -> Option<&'a ViewCard> {
    let near = |card: &&ViewCard| rows_of(card, index).0.abs_diff(start) <= delta.unsigned_abs();
    let farthest = |mut cards: Box<dyn Iterator<Item = &'a ViewCard> + 'a>| {
        let first = cards.next()?;
        Some(cards.take_while(near).last().unwrap_or(first))
    };
    let cards = view.cards.iter();
    if delta < 0 {
        farthest(Box::new(cards.rev().filter(move |card| card.last < cursor)))
    } else {
        farthest(Box::new(cards.filter(move |card| card.first > cursor)))
    }
}
