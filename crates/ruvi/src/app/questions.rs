//! When a question that opens by itself (from a plugin, a package change,
//! folder trust or a recovery copy) may open and be answered: it never
//! interrupts the user's writing (decision 0044).
//!
//! It opens once the keyboard was still for `question_delay`, never while the
//! user writes in a file or in a text box that holds a text, and takes its
//! first key or click only after the same time. Over a plugin's window that
//! plugin's question opens even so ([`may_open_over_window`]). A question the
//! user asked for (finishing a review) takes keys at once.
//!
//! A plugin's window with a text field waits in the same way.

use std::time::{Duration, Instant};

use ruvi_core::overlays::DialogInput;
use ruvi_modal::KeyPress;

use crate::external_plugins::views::{self, PluginViews};
use crate::*;

/// The keyboard, as the questions see it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Questions {
    /// `question_delay` in `config.toml`.
    delay: Duration,
    last_key: Instant,
    /// The keyboard was still before that key.
    paused: bool,
    /// When the question on the screen opened by itself, until it takes a key.
    opened: Option<Instant>,
}

impl Questions {
    pub(crate) const fn new(delay: Duration, now: Instant) -> Self {
        Self {
            delay,
            last_key: now,
            paused: false,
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
        self.paused = still;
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
pub(crate) fn may_open(
    editor: &EditorState,
    modal: &ModalEngine,
    services: &RuntimeServices,
) -> bool {
    !is_writing(editor, modal, services) && is_free(editor, modal, services)
}

/// The plugin whose own question may open though a text waits under its
/// window: the window has every key, so nobody writes there. Its own field is
/// the only place to type. The questions of others go on waiting.
pub(crate) fn may_open_over_window(
    editor: &EditorState,
    modal: &ModalEngine,
    services: &RuntimeServices,
) -> Option<String> {
    window_owner(services)
        .filter(|_| !in_field(services) && is_free(editor, modal, services))
        .map(str::to_owned)
}

/// Whether the question of `plugin` on the screen would now cut a text in two,
/// because the window it opened over is gone.
pub(crate) fn lost_its_window(
    plugin: &str,
    editor: &EditorState,
    modal: &ModalEngine,
    services: &RuntimeServices,
) -> bool {
    is_writing(editor, modal, services) && window_owner(services) != Some(plugin)
}

/// The plugin whose window has the keyboard.
fn window_owner(services: &RuntimeServices) -> Option<&str> {
    let plugins = &services.plugins;
    let in_window = plugins.focused() == Some(views::PLUGIN_NAME);
    let views = plugins.get::<PluginViews>().filter(|_| in_window)?;
    views.front_owner()
}

/// Whether the user is writing in the field of the window that has the keyboard.
fn in_field(services: &RuntimeServices) -> bool {
    window_owner(services).is_some()
        && services
            .plugins
            .get::<PluginViews>()
            .is_some_and(PluginViews::is_writing)
}

/// Whether the user is in the middle of something they write: any mode but
/// Normal, or a text in the focused text box or window field.
fn is_writing(editor: &EditorState, modal: &ModalEngine, services: &RuntimeServices) -> bool {
    modal.mode() != Mode::Normal
        || in_field(services)
        || services.externals.as_ref().is_some_and(|ext| {
            let docked = &ext.plugin_ui().docked;
            docked.is_writing(editor.active_tab_id())
        })
}

/// Shows the windows with a field that may open now, as a question may: all of
/// them, or those of the plugin whose window has the keyboard. Returns whether
/// the screen changed.
pub(crate) fn show_windows(
    editor: &EditorState,
    modal: &ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    let of = may_open_over_window(editor, modal, services);
    let any = may_open(editor, modal, services);
    let Some(views) = services.plugins.get_mut::<PluginViews>() else {
        return false;
    };
    views.set_delay(services.questions.delay);
    let shown = (any || of.is_some()) && views.show_waiting(of.filter(|_| !any).as_deref());
    views.note_front(editor.dialog().is_none(), Instant::now());
    shown
}

/// Whether the key just noted is for the window that has the keyboard. The
/// field of a window takes its first key as a question does: after a pause,
/// once it was on the screen long enough.
pub(crate) fn window_takes_input(services: &mut RuntimeServices) -> bool {
    let paused = services.questions.paused;
    front_field_takes(services, paused)
}

/// The same for a paste.
pub(crate) fn window_takes_paste(services: &mut RuntimeServices) -> bool {
    let paused = services.questions.is_idle(services.questions.delay);
    front_field_takes(services, paused)
}

/// Whether a click now is for the window that has the keyboard.
pub(crate) fn window_takes_click(services: &mut RuntimeServices) -> bool {
    let delay = services.questions.delay;
    let views = services.plugins.get_mut::<PluginViews>();
    views.is_none_or(|views| views.takes_click(delay, Instant::now()))
}

fn front_field_takes(services: &mut RuntimeServices, paused: bool) -> bool {
    if window_owner(services).is_none() {
        return true;
    }
    let delay = services.questions.delay;
    let views = services.plugins.get_mut::<PluginViews>();
    views.is_none_or(|views| views.takes_input(paused, delay, Instant::now()))
}

/// Whether no key is pending, no other question is open and the keyboard is
/// still.
fn is_free(editor: &EditorState, modal: &ModalEngine, services: &RuntimeServices) -> bool {
    !modal.waits_for_key()
        && !modal.has_pending_confirm()
        && !services.dialog.is_open()
        && editor.dialog().is_none()
        && !services.programs.is_running()
        && services.questions.is_idle(services.questions.delay)
}

#[cfg(test)]
#[path = "questions_tests.rs"]
pub(crate) mod tests;
