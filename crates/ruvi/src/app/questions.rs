//! When a question that opens by itself (from a plugin, a package change,
//! folder trust or a recovery copy) may open and be answered: it never
//! interrupts the user's writing (decision 0044).
//!
//! It opens once the keyboard was still for `question_delay`, never while the
//! user writes in a file or in a text box that holds a text, and takes its first key or click only after the
//! same time. A question the user asked for (finishing a review) takes keys at once.

use std::time::{Duration, Instant};

use ruvi_core::overlays::DialogInput;
use ruvi_modal::KeyPress;

use crate::external_plugins::views;
use crate::*;

/// The keyboard, as the questions see it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Questions {
    /// `question_delay` in `config.toml`.
    delay: Duration,
    last_key: Instant,
    /// When the question on the screen opened by itself, until it takes a key.
    opened: Option<Instant>,
}

impl Questions {
    pub(crate) const fn new(delay: Duration, now: Instant) -> Self {
        Self {
            delay,
            last_key: now,
            opened: None,
        }
    }

    pub(crate) const fn set_delay(&mut self, delay: Duration) {
        self.delay = delay;
    }

    /// Notes that a question opened by itself at `now`.
    pub(crate) const fn opened(&mut self, now: Instant) {
        self.opened = Some(now);
    }

    /// Notes `key`, pressed now with a question on the screen (`asked`), and
    /// returns what it does there; `None` when it isn't for the question.
    pub(crate) fn answer(&mut self, key: KeyPress, asked: bool) -> Option<DialogInput> {
        let early = self.key(Instant::now(), asked);
        super::dialog::input_for_key(key).filter(|_| asked && !early)
    }

    /// What the mouse `input` does to the question on the screen; `None` when
    /// it came too early to be meant for it.
    pub(crate) fn click(&self, input: Option<DialogInput>) -> Option<DialogInput> {
        input.filter(|_| self.is_seen(Instant::now()))
    }

    /// Whether the question on the screen is there long enough to answer it.
    fn is_seen(&self, now: Instant) -> bool {
        self.opened
            .is_none_or(|opened| now.duration_since(opened) >= self.delay)
    }

    /// Notes a key at `now`. Returns whether the question on the screen
    /// (`asked`) must not get it: it was likely typed for something else.
    fn key(&mut self, now: Instant, asked: bool) -> bool {
        let still = now.duration_since(self.last_key) >= self.delay;
        self.last_key = now;
        let early = asked && self.opened.is_some() && !(still && self.is_seen(now));
        if !early {
            self.opened = None;
        }
        early
    }

    /// How long until the keyboard counts as still; `None` when it does.
    pub(crate) fn wait(&self, now: Instant) -> Option<Duration> {
        let left = self.idle_in(self.delay, now);
        (!left.is_zero()).then_some(left)
    }

    /// Whether no key was pressed for `time`.
    pub(crate) fn is_idle(&self, time: Duration) -> bool {
        self.idle_in(time, Instant::now()).is_zero()
    }

    /// How long until no key was pressed for `time`; zero when that is so.
    pub(crate) fn idle_in(&self, time: Duration, now: Instant) -> Duration {
        time.saturating_sub(now.duration_since(self.last_key))
    }
}

/// Whether a question may open by itself: nobody writes, no key is pending, no
/// other question is open and the keyboard is still.
///
/// A plugin's window takes every key and has no place to type, so with one in
/// front nobody writes, whatever the mode and the text box under it.
pub(crate) fn may_open(
    editor: &EditorState,
    modal: &ModalEngine,
    services: &RuntimeServices,
) -> bool {
    let writing = services.externals.as_ref().is_some_and(|ext| {
        let docked = &ext.plugin_ui().docked;
        docked.is_writing(editor.active_tab_id())
    });
    let in_window = services.plugins.focused() == Some(views::PLUGIN_NAME);
    (in_window || (modal.mode() == Mode::Normal && !writing))
        && modal.pending_keys().is_empty()
        && modal.count().is_none()
        && !modal.has_pending_confirm()
        && !services.dialog.is_open()
        && editor.dialog().is_none()
        && services.questions.is_idle(services.questions.delay)
}

#[cfg(test)]
#[path = "questions_tests.rs"]
mod tests;
