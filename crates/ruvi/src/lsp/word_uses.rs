//! Lights the uses of what the cursor rests on (`highlight_word`), as Neovim
//! does with `vim.lsp.buf.document_highlight` on `CursorHold`.
//!
//! The servers are asked once the cursor and the text were still for
//! `updatetime`. The editor puts the light out by itself when one of them
//! changes ([`EditorState::set_word_uses`]).

use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_modal::Mode;
use ruvi_protocols::lsp::navigate::{NavKind, NavOutcome, NavReply};

use super::signature::Place;
use super::sync::LspSync;

/// Everything the uses need between two ticks.
#[derive(Debug, Default)]
pub(super) struct WordState {
    /// Where the cursor rests, and when to ask about it.
    resting: Option<(Place, Instant)>,
    /// What was last asked about.
    asked: Option<Place>,
    /// One question at a time: the next waits for its answer.
    pending: Option<(u64, Place)>,
}

impl LspSync {
    /// Asks about the place where the cursor was still for `delay`; `None`
    /// turns the light off. Returns whether the screen needs a redraw.
    pub fn word_tick(
        &mut self,
        editor: &mut EditorState,
        mode: Mode,
        delay: Option<Duration>,
        now: Instant,
    ) -> bool {
        let Some(delay) = delay else {
            self.word = WordState::default();
            return editor.clear_word_uses();
        };
        let place = Place::of_cursor(editor);
        let state = &mut self.word;
        // A file that closes may take the answer about it along.
        state
            .pending
            .take_if(|(_, asked)| asked.buffer != place.buffer);
        if !matches!(mode, Mode::Normal | Mode::Insert) || state.asked == Some(place) {
            state.resting = None;
            return false;
        }
        let due = match state.resting {
            Some((rest, due)) if rest == place => due,
            _ => now + delay,
        };
        state.resting = Some((place, due));
        if due > now || state.pending.is_some() {
            return false;
        }
        state.resting = None;
        state.asked = Some(place);
        let rope = editor.active_buffer().rope();
        let byte = rope.char_to_byte(editor.cursor().0.min(rope.len_chars()));
        let asked = self.ask_nav(editor, NavKind::Uses, byte);
        self.word.pending = asked.map(|asked| (asked.id, place));
        false
    }

    /// Time until the next question, for the event loop's timeout.
    #[must_use]
    pub fn word_wait(&self, now: Instant) -> Option<Duration> {
        // An answer wakes the loop.
        let waits = self.word.pending.is_none();
        let (_, due) = self.word.resting.filter(|_| waits)?;
        Some(due.saturating_duration_since(now))
    }

    /// Lights the answer, unless the cursor or the text moved on.
    pub(super) fn finish_word_uses(&mut self, editor: &mut EditorState, reply: NavReply) -> bool {
        let state = &mut self.word;
        let Some((_, place)) = state.pending.take_if(|(id, _)| *id == reply.id) else {
            return false;
        };
        match reply.outcome {
            NavOutcome::Uses(uses) if place == Place::of_cursor(editor) => {
                editor.set_word_uses(uses);
                true
            }
            NavOutcome::Uses(_) | NavOutcome::Stale => {
                // Ask again when the cursor rests there once more.
                state.asked = None;
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "word_uses_tests.rs"]
mod tests;
