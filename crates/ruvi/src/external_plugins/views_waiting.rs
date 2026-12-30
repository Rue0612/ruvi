//! Windows with a text field open as a question does (decisions 0044 and
//! 0098): not while the user writes somewhere else, and the field takes keys
//! only once the user could see it. Until then the window waits here.
//! [`crate::app::questions`] says when.

use std::time::{Duration, Instant};

use ruvi_protocols::plugin::{View, ViewId};

use super::PluginViews;

impl PluginViews {
    /// Opens a view that `owner` asked for. One with a field waits for
    /// [`Self::show_waiting`].
    ///
    /// # Errors
    /// The same as [`Self::open`].
    pub fn ask(&mut self, owner: &str, view: View) -> Result<ViewId, String> {
        let waits = view.field.is_some();
        let id = self.open(owner, view)?;
        if waits && let Some(index) = self.views.iter().position(|v| v.id == id) {
            let open = self.views.remove(index);
            self.waiting.push(open);
        }
        Ok(id)
    }

    /// Shows the waiting views, only those of the plugin `of` if there is one.
    /// Returns whether there were any.
    pub(crate) fn show_waiting(&mut self, of: Option<&str>) -> bool {
        let (shown, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|v| of.is_none_or(|owner| v.owner == owner));
        self.waiting = waiting;
        let shown: Vec<super::OpenView> = shown;
        let any = !shown.is_empty();
        for open in shown {
            self.views.insert(self.place_for(&open.owner), open);
        }
        any
    }

    /// Notes at `now` which field the user sees. `clear`: no question is over
    /// the windows. A field that a window or a question covers starts again.
    pub(crate) fn note_front(&mut self, clear: bool, now: Instant) {
        let front = self
            .views
            .len()
            .checked_sub(1)
            .filter(|_| clear && self.is_drawn(self.screen));
        for (index, open) in self.views.iter_mut().enumerate() {
            let Some(field) = open.field.as_mut() else {
                continue;
            };
            if Some(index) == front {
                field.seen = field.seen.or(Some(now));
            } else {
                field.seen = None;
                field.used = false;
            }
        }
    }

    /// Whether the topmost view takes what is typed at `now`. The first input
    /// of its field must come after a pause (`paused`), and `delay` after the
    /// field came on the screen. A view without one, or too large for the
    /// screen, takes no text, so it always does.
    pub(crate) fn takes_input(&mut self, paused: bool, delay: Duration, now: Instant) -> bool {
        if !self.is_drawn(self.screen) {
            return true;
        }
        let Some(field) = self.views.last_mut().and_then(|v| v.field.as_mut()) else {
            return true;
        };
        let read = |seen| now.duration_since(seen) >= delay;
        field.used |= paused && field.seen.is_some_and(read);
        field.used
    }

    /// Whether the topmost view takes a click at `now`: one with a field only
    /// `delay` after it came on the screen, as a question does.
    pub(crate) fn takes_click(&self, delay: Duration, now: Instant) -> bool {
        if delay.is_zero() || !self.is_drawn(self.screen) {
            return true;
        }
        let Some(field) = self.views.last().and_then(|v| v.field.as_ref()) else {
            return true;
        };
        let read = |seen| now.duration_since(seen) >= delay;
        field.used || field.seen.is_some_and(read)
    }
}
