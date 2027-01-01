//! What of a window's cards was on the screen (decision 0142). A key that
//! answers a card (`reads`) works only once every row of it was drawn, and the
//! last one for `question_delay`, as a yes in a review does (decision 0061).
//! The same rule says whether a text with a name (`page`) was read, which its
//! plugin hears with the next key or when the window closes (decision 0154).

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use ruvi_protocols::plugin::View;

use super::super::views_draw::{Layout, RowIndex, row_index, shown_scroll};
use super::cards::rows_of;
use super::{OpenView, Outgoing, PluginViews, UiClosedParams};

/// Checks that what has a name to be read is only a text.
pub(super) fn check(view: &View) -> Result<(), String> {
    if view.page.is_some() && (view.list || view.field.is_some()) {
        return Err("a view with `page` can't have `list` or `field`".to_owned());
    }
    Ok(())
}

/// How much of one card, or of a page, was drawn.
#[derive(Clone, Debug, Default)]
struct Seen {
    /// Its rows that were, counted from its first.
    rows: BTreeSet<usize>,
    /// Since when all of them were, with the card still on the screen.
    whole: Option<Instant>,
}

impl Seen {
    /// Notes the rows `drawn` of what has `height` rows from `start` on.
    fn note(
        &mut self,
        (start, height): (usize, usize),
        drawn: &std::ops::Range<usize>,
        now: Instant,
    ) {
        let shown = drawn.start.max(start)..drawn.end.min(start + height);
        if shown.is_empty() {
            self.whole = None;
            return;
        }
        self.rows.extend(shown.map(|row| row - start));
        if self.rows.len() == height {
            self.whole = self.whole.or(Some(now));
        }
    }

    /// Whether all of it was drawn, the last row `delay` before `now`.
    fn is_read(&self, delay: Duration, now: Instant) -> bool {
        self.whole
            .is_some_and(|since| now.duration_since(since) >= delay)
    }
}

/// How much of each card was drawn, in a window with `cols` columns of text.
#[derive(Clone, Debug, Default)]
pub(super) struct Reading {
    cols: usize,
    /// One for each of the view's cards.
    cards: Vec<Seen>,
    /// All of the text, in a view with a `page`.
    page: Seen,
}

impl Reading {
    /// Notes the `rows` rows that were drawn from row `scroll` on.
    fn note(&mut self, view: &View, index: &RowIndex, drawn: std::ops::Range<usize>, now: Instant) {
        self.cards.resize_with(view.cards.len(), Seen::default);
        for (seen, card) in self.cards.iter_mut().zip(&view.cards) {
            seen.note(rows_of(card, index), &drawn, now);
        }
        if view.page.is_some() {
            self.page.note((0, index.total()), &drawn, now);
        }
    }

    /// Something covers the window: what was read has to be on the screen for
    /// a while again.
    fn cover(&mut self) {
        for seen in self.cards.iter_mut().chain([&mut self.page]) {
            seen.whole = None;
        }
    }

    /// What is still read when `new` takes the place of `old`. A card counts
    /// only with the same name and text. One that moved must stand still again
    /// for a while. One that the cursor is on without the user having gone
    /// there starts from nothing: a key on its way was for the other one.
    pub(super) fn carried(
        mut self,
        (old, from): (&View, usize),
        (new, to): (&View, usize),
    ) -> Self {
        let places = old.cards.iter().enumerate();
        let places: BTreeMap<&str, usize> = places.map(|(at, c)| (c.id.as_str(), at)).collect();
        let chosen = old.card_at(from).map(|card| card.id.as_str());
        let cards = new.cards.iter().map(|card| {
            let taken = card.first == to && chosen != Some(card.id.as_str());
            let same = places.get(card.id.as_str()).filter(|_| !taken);
            same.filter(|&&at| {
                let was = &old.cards[at];
                old.lines[was.first..=was.last] == new.lines[card.first..=card.last]
            })
            .and_then(|&at| {
                let mut seen = std::mem::take(self.cards.get_mut(at)?);
                seen.whole = seen.whole.filter(|_| old.cards[at].first == card.first);
                Some(seen)
            })
            .unwrap_or_default()
        });
        let cards = cards.collect();
        let same = old.page == new.page && old.lines == new.lines;
        Self {
            cols: self.cols,
            cards,
            page: if same { self.page } else { Seen::default() },
        }
    }
}

impl OpenView {
    /// Whether the user could read all of the chosen card, the last row of it
    /// `delay` before `now`. If a row was never drawn, scrolls to it.
    pub(super) fn is_read(&mut self, layout: &Layout, delay: Duration, now: Instant) -> bool {
        let Some(at) = self.view.cards.iter().position(|c| c.first == self.cursor) else {
            return false;
        };
        let reading = self.reading.get_mut();
        let Some(seen) = reading
            .cards
            .get(at)
            .filter(|_| reading.cols == layout.cols())
        else {
            return false;
        };
        let index = row_index(self.wrapped.get_mut(), &self.view, layout.cols());
        let (start, height) = rows_of(&self.view.cards[at], index);
        if let Some(missing) = (0..height).find(|row| !seen.rows.contains(row)) {
            let last = height.saturating_sub(layout.rows());
            self.scroll = start + missing.min(last);
            return false;
        }
        seen.is_read(delay, now)
    }

    /// The name of its page, if the user could read all of it, the last row
    /// `delay` before `now`.
    pub(super) fn read_page(&self, delay: Duration, now: Instant) -> Option<String> {
        let read = self.reading.borrow().page.is_read(delay, now);
        self.view.page.clone().filter(|_| read)
    }
}

impl PluginViews {
    /// Sets how long a card must be on the screen before a key answers it.
    pub(crate) fn set_delay(&mut self, delay: Duration) {
        self.delay = delay;
    }

    /// Closes the topmost view at `now`, and tells its plugin.
    pub(super) fn close_top(&mut self, now: Instant) {
        if let Some(open) = self.views.pop() {
            let params = UiClosedParams {
                view: open.id,
                read: open.read_page(self.delay, now),
            };
            self.outbox.push(Outgoing::Closed {
                plugin: open.owner,
                params,
            });
        }
    }

    /// Notes what a frame of size `term` that reached the screen at `now`
    /// showed of the cards. `clear`: nothing is over the windows.
    pub(crate) fn note_shown(&self, term: (u16, u16), clear: bool, now: Instant) {
        let front = self.views.len().checked_sub(1).filter(|_| clear);
        for (at, open) in self.views.iter().enumerate() {
            if open.view.cards.is_empty() && open.view.page.is_none() {
                continue;
            }
            let mut reading = open.reading.borrow_mut();
            let layout = self.layout_of(open, term).filter(|_| Some(at) == front);
            let Some(layout) = layout else {
                reading.cover();
                continue;
            };
            if reading.cols != layout.cols() {
                // Lines wrap elsewhere now.
                *reading = Reading {
                    cols: layout.cols(),
                    ..Reading::default()
                };
            }
            let mut wrapped = open.wrapped.borrow_mut();
            let index = row_index(&mut wrapped, &open.view, layout.cols());
            let top = shown_scroll(open.shown(), index, open.scroll, layout.rows());
            reading.note(&open.view, index, top..top + layout.rows(), now);
        }
    }
}
