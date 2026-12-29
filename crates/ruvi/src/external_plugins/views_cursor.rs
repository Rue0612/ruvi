//! Where the cursor of a plugin window goes: keys and the wheel move it, a
//! click puts it on a line.

use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::plugin::{UiKeyParams, View};
use ruvi_tui::ui::MouseEvent;

use super::super::views_draw::{
    Shown, content_rows, legend_rows, row_index, scroll_for_span, shown_scroll,
};
use super::copy;
use super::field::{first_choice, is_choice};
use super::{MIN_COLS, OpenView, Outgoing, PluginViews, Rect};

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
    (wanted..=last)
        .chain((first..wanted).rev())
        .find(|&line| can_stop(view, line))
        .unwrap_or(wanted)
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
    /// Moves the cursor `delta` choices in a window drawn at `rect`. Past the
    /// first and the last one the text scrolls, with the cursor still on
    /// screen.
    fn move_cursor(&mut self, delta: isize, rect: Option<Rect>) {
        let rows = rect.map_or(1, |r| content_rows(&self.view, r));
        let inner_cols = rect.map_or(usize::from(MIN_COLS - 2), |r| {
            usize::from(r.width.saturating_sub(2))
        });
        let index = row_index(self.wrapped.get_mut(), &self.view, inner_cols);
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

    /// What is drawn at screen cell (`column`, `row`) of a window at `rect`.
    fn hit(&mut self, rect: Rect, column: u16, row: u16) -> Option<Hit> {
        if column <= rect.left || column + 1 >= rect.left + rect.width {
            return None;
        }
        let inner_cols = usize::from(rect.width.saturating_sub(2));
        let inner_rows = usize::from(rect.height.saturating_sub(2));
        let rows = inner_rows.saturating_sub(legend_rows(&self.view, inner_cols, inner_rows));
        let below = usize::from(row.checked_sub(rect.top + 1)?);
        if below >= rows {
            return None;
        }
        let index = row_index(self.wrapped.get_mut(), &self.view, inner_cols);
        let shown = Shown {
            view: &self.view,
            field: self.field.as_ref(),
            cursor: self.cursor,
            copied: self.copied,
            scroll: self.scroll,
        };
        let first = shown_scroll(shown, index, self.scroll, rows);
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
        // Keep what is on screen where it is.
        self.scroll = first;
        Some(hit)
    }
}

impl PluginViews {
    /// Moves the cursor line (a `list` view) or scrolls the topmost view.
    pub(super) fn move_by(&mut self, delta: isize, term: (u16, u16)) {
        let rect = self
            .views
            .last()
            .and_then(|v| self.rect_of(&v.view, term.0, term.1));
        if let Some(open) = self.views.last_mut() {
            open.move_cursor(delta, rect);
        }
    }

    /// A left click. On a field it gives it the keyboard. On a choice the
    /// cursor goes there, and the view's `<CR>` key, if it has one, is pressed.
    /// On the text to copy it copies it. Returns whether the click was on one
    /// of them.
    pub(crate) fn click(&mut self, mouse: MouseEvent, term: (u16, u16)) -> bool {
        let rect = self
            .views
            .last()
            .and_then(|v| self.rect_of(&v.view, term.0, term.1));
        let Some((open, rect)) = self.views.last_mut().zip(rect) else {
            return false;
        };
        let line = match open.hit(rect, mouse.column, mouse.row) {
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
            Some(Hit::Line(line)) if can_stop(&open.view, line) => line,
            _ => return false,
        };
        open.cursor = line;
        open.copied = false;
        if let Some(field) = open.field.as_mut() {
            field.focus(false);
        }
        let enter = KeyPress::new(KeyCode::Enter, KeyModifiers::NONE);
        if let Some(&(_, index)) = open.keys.iter().find(|(press, _)| *press == enter) {
            let params = UiKeyParams {
                view: open.id,
                action: open.view.keys[index].action.clone(),
                line: Some(line),
            };
            self.outbox.push(Outgoing::Key {
                plugin: open.owner.clone(),
                params,
            });
        }
        self.copy_if_chosen(term);
        true
    }
}
