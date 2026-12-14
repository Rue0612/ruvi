//! Keys of the plugin review screen (`review/propose`). The keys match the
//! footer that `ruvi_tui::ui::review` draws: `]c` / `[c` move between hunks,
//! `a` / `r` accept or reject a hunk, `A` / `R` a whole file, `v` switches
//! the layout, `Enter` applies, `q` / `Esc` cancel. `Tab` / `Shift-Tab`
//! move between files.

use ruvi_core::editor::EditorState;
use ruvi_core::review::ReviewSession;
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_protocols::plugin::ReviewId;

use super::host_ui::PluginUi;

/// First key of the two-key hunk motions (`]c` next, `[c` previous).
const NEXT_PREFIX: char = ']';
const PREV_PREFIX: char = '[';
/// Second key of the hunk motions.
const HUNK_SUFFIX: char = 'c';
const ACCEPT_HUNK: char = 'a';
const REJECT_HUNK: char = 'r';
const ACCEPT_FILE: char = 'A';
const REJECT_FILE: char = 'R';
const TOGGLE_LAYOUT: char = 'v';
const CANCEL: char = 'q';

/// Pending first key of a two-key motion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReviewKeys {
    prefix: Option<char>,
}

/// What a key did on the review screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReviewKeyOutcome {
    /// No review is on screen; the key goes on to the editor.
    NotHandled,
    /// The review took the key (the screen may have changed).
    Handled,
    /// The review took the key and has something to tell the user.
    Message(String),
}

impl PluginUi {
    /// Feeds `key` to the review on screen. While a review is on screen it
    /// takes every key, so nothing reaches the buffers behind it.
    pub(crate) fn handle_review_key(
        &mut self,
        key: KeyPress,
        editor: &mut EditorState,
    ) -> ReviewKeyOutcome {
        if self.reviews.store().active().is_none() {
            self.review_keys.prefix = None;
            return ReviewKeyOutcome::NotHandled;
        }
        let key = key.normalized();
        let plain = !key.modifiers.ctrl && !key.modifiers.alt;
        if let Some(prefix) = self.review_keys.prefix.take() {
            if plain && key.code == KeyCode::Char(HUNK_SUFFIX) {
                self.move_hunk(prefix == NEXT_PREFIX);
            }
            return ReviewKeyOutcome::Handled;
        }
        match key.code {
            KeyCode::Enter => {
                return self
                    .finish_review(editor)
                    .map_or(ReviewKeyOutcome::Handled, ReviewKeyOutcome::Message);
            }
            KeyCode::Esc => self.cancel_review(),
            KeyCode::Tab => self.with_session(ReviewSession::next_file),
            KeyCode::BackTab => self.with_session(ReviewSession::prev_file),
            KeyCode::Char(ch) if plain => self.char_key(ch),
            _ => {}
        }
        ReviewKeyOutcome::Handled
    }

    fn char_key(&mut self, ch: char) {
        match ch {
            NEXT_PREFIX | PREV_PREFIX => self.review_keys.prefix = Some(ch),
            ACCEPT_HUNK => self.with_session(ReviewSession::accept_hunk),
            REJECT_HUNK => self.with_session(ReviewSession::reject_hunk),
            ACCEPT_FILE => self.with_session(|s| {
                s.accept_file();
                true
            }),
            REJECT_FILE => self.with_session(|s| {
                s.reject_file();
                true
            }),
            TOGGLE_LAYOUT => self.with_session(|s| {
                s.toggle_layout();
                true
            }),
            CANCEL => self.cancel_review(),
            _ => {}
        }
    }

    fn move_hunk(&mut self, forward: bool) {
        self.with_session(|s| {
            if forward {
                s.next_hunk()
            } else {
                s.prev_hunk()
            }
        });
    }

    /// Runs `change` on the review on screen and, when it moved, makes the
    /// flow node anchored at the new hunk the active one.
    fn with_session(&mut self, change: impl FnOnce(&mut ReviewSession) -> bool) {
        let Some(session) = self.reviews.store_mut().active_mut() else {
            return;
        };
        if !change(session) {
            return;
        }
        let review = ReviewId(session.id);
        let hunk = session.active_hunk;
        let Some(file) = session
            .files
            .get(session.active_file)
            .map(|f| f.path.clone())
        else {
            return;
        };
        let _ = self
            .flows
            .activate_at_review_hunk(review, &file, Some(hunk));
    }
}

#[cfg(test)]
#[path = "review_keys_tests.rs"]
mod tests;
