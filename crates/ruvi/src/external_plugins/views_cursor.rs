//! Where the cursor of a plugin window goes: keys and the wheel move it, a
//! click puts it on a line.

use std::time::Instant;

use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{UiKeyParams, View};
use ruvi_tui::ui::MouseEvent;

use super::super::views_draw::{Layout, row_index, scroll_for_span, shown_scroll};
use super::copy;
use super::field::{first_choice, is_choice};
use super::{MIN_COLS, OpenView, Outgoing, PluginViews};

/// Whether the cursor of `view` may be on line `line`: a choice of the list,
/// below the field if there is one.
pub(in crate::external_plugins) fn can_stop(view: &View, line: usize) -> bool {
    is_choice(view, line) && view.can_select(line)
}

/// The line `view` asks for, or else `now`, among its lines: the nearest one
/// the cursor may stop on, looking down first.
pub(super) fn line_in(view: &View, now: usize) -> usize {
    let last = view.lines.len().saturating_sub(1);
    let first = first_choice(view).unwrap_or(0);
    let wanted = view.cursor.unwrap_or(now).min(last).max(first);
    let wanted = view.card_at(wanted).map_or(wanted, |card| card.first);
    (wanted..=last)
        .chain((first..wanted).rev())
        .find(|&line| can_stop(view, line))
        .unwrap_or(wanted)
}

/// Whether `new` shows another text than `old`, by its title, and so starts at
/// its top. What has a choice follows its cursor instead.
pub(super) fn is_another_text(old: &View, new: &View) -> bool {
    let has_choice = (0..new.lines.len()).any(|line| can_stop(new, line));
    !has_choice && old.title != new.title
}

/// What a click landed on.
enum Hit {
    Field,
    Line(usize),
}

/// The line `delta` choices away from `from`, or as far as they go, and the
/// steps there was no choice for.
fn step(view: &View, from: usize, delta: isize) -> (usize, usize) {
    let first = first_choice(view).unwrap_or(0);
    let mut at = from;
    let mut left = delta.unsigned_abs();
    while left > 0 {
        let wanted = |&line: &usize| can_stop(view, line);
        let next = if delta < 0 {
            (first..at).rev().find(wanted)
        } else {
            (at + 1..view.lines.len()).find(wanted)
        };
        let Some(next) = next else {
            break;
        };
        at = next;
        left -= 1;
    }
    (at, left)
}

impl OpenView {
    /// Moves the cursor `delta` choices in a window drawn as `layout`. Past the
    /// first and the last one the text scrolls, with the cursor still on
    /// screen.
    fn move_cursor(&mut self, delta: isize, layout: Option<Layout>) {
        let (rows, cols) = layout.map_or((1, usize::from(MIN_COLS)), |l| (l.rows(), l.cols()));
        if self
            .field
            .as_ref()
            .is_some_and(super::field::Field::has_keys)
        {
            let (current, max_scroll) = {
                let mut wrapped = self.wrapped.borrow_mut();
                let index = row_index(&mut wrapped, &self.view, cols);
                let max_scroll = index.total().saturating_sub(rows);
                let current = shown_scroll(self.shown(), index, self.scroll, rows);
                (current, max_scroll)
            };
            self.scroll = current.saturating_add_signed(delta).min(max_scroll);
            if let Some(field) = self.field.as_mut() {
                field.set_scrolled_away(true);
            }
            return;
        }
        if self.view.card_at(self.cursor).is_some() {
            self.move_card(delta, rows, cols);
            return;
        }
        let index = row_index(self.wrapped.get_mut(), &self.view, cols);
        let total = index.total();
        let max_scroll = total.saturating_sub(rows);
        if !can_stop(&self.view, self.cursor) {
            self.scroll = self.scroll.saturating_add_signed(delta).min(max_scroll);
            return;
        }
        let (cursor, left) = step(&self.view, self.cursor, delta);
        self.cursor = cursor;
        let (start, height) = index.span(cursor);
        let scroll = scroll_for_span(self.scroll, start, height, total, rows);
        let beyond = if delta < 0 {
            // Up, no further than the cursor's last row at the bottom.
            let lowest = (start + height).saturating_sub(rows).min(start);
            scroll.saturating_sub(left).max(lowest)
        } else {
            scroll.saturating_add(left).min(start).min(max_scroll)
        };
        self.scroll = if left > 0 { beyond } else { scroll };
    }

    /// What is drawn at screen cell (`column`, `row`) of a window drawn as
    /// `layout`.
    fn hit(&mut self, layout: &Layout, column: u16, row: u16) -> Option<Hit> {
        let area = layout.area;
        if !(area.col..area.col + area.width).contains(&column) {
            return None;
        }
        let rows = layout.rows();
        let below = usize::from(row.checked_sub(layout.text.row)?);
        if below >= rows {
            return None;
        }
        let mut wrapped = self.wrapped.borrow_mut();
        let index = row_index(&mut wrapped, &self.view, layout.cols());
        let first = shown_scroll(self.shown(), index, self.scroll, rows);
        let at = first + below;
        if at >= index.total() {
            return None;
        }
        let in_field = |(start, height)| at >= start && at < start + height;
        let hit = if index.field().is_some_and(in_field) {
            Hit::Field
        } else {
            Hit::Line(index.line_at(at))
        };
        drop(wrapped);
        // Keep what is on screen where it is.
        self.scroll = first;
        Some(hit)
    }
}

impl PluginViews {
    /// Sends key `index` of the topmost view to its plugin, with the line the
    /// cursor is on. One that answers a card goes only if the card was read.
    pub(super) fn press(&mut self, index: usize, term: (u16, u16), now: Instant) {
        let layout = self.views.last().and_then(|v| self.layout_of(v, term));
        let delay = self.delay;
        let Some(open) = self.views.last_mut() else {
            return;
        };
        if open.view.keys[index].reads
            && !layout.is_some_and(|layout| open.is_read(&layout, delay, now))
        {
            return;
        }
        let at = open.cursor;
        let params = UiKeyParams {
            view: open.id,
            action: open.view.keys[index].action.clone(),
            line: can_stop(&open.view, at).then_some(at),
            card: open.view.card_at(at).map(|card| card.id.clone()),
            read: open.read_page(delay, now),
        };
        self.outbox.push(Outgoing::Key {
            plugin: open.owner.clone(),
            params,
        });
    }

    /// Moves the cursor line (a `list` view) or scrolls the topmost view.
    pub(super) fn move_by(&mut self, delta: isize, term: (u16, u16)) {
        let layout = self.views.last().and_then(|v| self.layout_of(v, term));
        if let Some(open) = self.views.last_mut() {
            open.move_cursor(delta, layout);
        }
    }

    /// A left click. On a field it gives it the keyboard. On a choice the
    /// cursor goes there, and the view's `<CR>` key, if it has one, is pressed.
    /// On the text to copy it copies it. Returns whether the click was on one
    /// of them.
    pub(crate) fn click(&mut self, mouse: MouseEvent, term: (u16, u16)) -> bool {
        self.click_at(mouse, term, Instant::now())
    }

    /// The same, for a click at `now`.
    pub(super) fn click_at(&mut self, mouse: MouseEvent, term: (u16, u16), now: Instant) -> bool {
        let layout = self.views.last().and_then(|v| self.layout_of(v, term));
        let Some((open, layout)) = self.views.last_mut().zip(layout) else {
            return false;
        };
        let line = match open.hit(&layout, mouse.column, mouse.row) {
            Some(Hit::Field) => {
                if let Some(field) = open.field.as_mut() {
                    field.focus(true);
                }
                return true;
            }
            Some(Hit::Line(line)) if copy::is_text(&open.view, line) => {
                self.copy_top(term);
                return true;
            }
            Some(Hit::Line(line)) => match open.view.card_at(line) {
                Some(card) => card.first,
                None if can_stop(&open.view, line) => line,
                None => return false,
            },
            None => return false,
        };
        open.cursor = line;
        open.copied = false;
        if let Some(field) = open.field.as_mut() {
            field.focus(false);
        }
        let enter = KeyPress::new(KeyCode::Enter, KeyModifiers::NONE);
        if let Some(&(_, index)) = open.keys.iter().find(|(press, _)| *press == enter) {
            self.press(index, term, now);
        }
        self.copy_if_chosen(term);
        true
    }
}
