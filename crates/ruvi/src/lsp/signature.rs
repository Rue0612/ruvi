//! The signature of the call being typed, above the cursor.
//!
//! It opens after a character the server names, such as `(` and `,`, or with
//! `<C-k>`. While it shows, each change of the text or the cursor asks again,
//! so the current parameter follows; it closes when the server has no call
//! there, with `<C-k>`, and with the insert.

use ruvi_core::coords::CharIdx;
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::tx::BufferVersion;
use ruvi_modal::{ModalEngine, Mode};
use ruvi_protocols::lsp::navigate::{NavKind, NavOutcome, NavReply};

use super::nav;
use super::sync::LspSync;
use super::sync_actions::NO_SERVER;

/// A place in a text: what a question is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) buffer: BufferId,
    version: BufferVersion,
    at: CharIdx,
}

impl Place {
    pub(super) fn of_cursor(editor: &EditorState) -> Self {
        Self {
            buffer: editor.active_buffer_id(),
            version: editor.active_buffer().version(),
            at: editor.cursor(),
        }
    }
}

#[derive(Debug)]
struct Question {
    id: u64,
    place: Place,
    /// `<C-k>`: a failure is said.
    by_key: bool,
}

/// Everything the signature needs between two ticks.
#[derive(Debug, Default)]
pub(super) struct SignatureState {
    /// One question at a time: the next waits for its answer.
    pending: Option<Question>,
    /// What was last asked about, or looked at with nothing to ask.
    seen: Option<Place>,
    /// Ask at every new place: it shows, or the text moved on before the
    /// answer.
    follows: bool,
}

impl LspSync {
    /// Keeps the signature in step with what is typed. Opens it by itself only
    /// when `automatic`. Returns whether the screen needs a redraw.
    pub fn signature_tick(
        &mut self,
        editor: &mut EditorState,
        modal: &ModalEngine,
        automatic: bool,
    ) -> bool {
        if !matches!(modal.mode(), Mode::Insert | Mode::Select) {
            // The next frame hides it, as it does the completion menu.
            self.signature = SignatureState::default();
            return false;
        }
        let place = place_of(editor, modal);
        let seen = self.signature.seen;
        if self.signature.pending.is_some() || seen == Some(place) {
            return false;
        }
        self.signature.seen = Some(place);
        let kind = if self.signature.follows {
            NavKind::SignatureHelp
        } else {
            // Moving the cursor opens nothing; typing and starting to do.
            let typed = seen.is_none_or(|seen| seen.version != place.version);
            match char_before(editor, place.at) {
                Some(ch) if automatic && typed && may_trigger(ch) => NavKind::SignatureAfter(ch),
                _ => return false,
            }
        };
        if !self.ask_signature(editor, kind, place, false) {
            self.signature.follows = false;
            return hide(editor);
        }
        false
    }

    /// `<C-k>`: opens the signature or closes the one that shows. Returns a
    /// message to show right away.
    pub(super) fn toggle_signature(&mut self, editor: &mut EditorState) -> Option<String> {
        if hide(editor) {
            self.signature.follows = false;
            self.signature.pending = None;
            return None;
        }
        let place = Place::of_cursor(editor);
        let asked = self.ask_signature(editor, NavKind::SignatureHelp, place, true);
        (!asked).then(|| NO_SERVER.to_owned())
    }

    fn ask_signature(
        &mut self,
        editor: &EditorState,
        kind: NavKind,
        place: Place,
        by_key: bool,
    ) -> bool {
        let rope = editor.active_buffer().rope();
        let byte = rope.char_to_byte(place.at.0.min(rope.len_chars()));
        let asked = self.ask_nav(editor, kind, byte);
        self.signature.pending = asked.map(|asked| Question {
            id: asked.id,
            place,
            by_key,
        });
        self.signature.pending.is_some()
    }

    /// Shows the answer to a signature question.
    pub(super) fn finish_signature(&mut self, editor: &mut EditorState, reply: NavReply) -> bool {
        let state = &mut self.signature;
        let Some(question) = state.pending.take_if(|question| question.id == reply.id) else {
            return false;
        };
        if question.place.buffer != editor.active_buffer_id() {
            state.follows = false;
            return hide(editor);
        }
        if let NavOutcome::Signature(_) = reply.outcome {
            // The text may have moved on. The next tick asks about it, and
            // until then this is nearer than nothing.
            state.follows = true;
            nav::show(editor, reply.kind, reply.outcome);
            return true;
        }
        let moved_on = question.place.version != editor.active_buffer().version();
        let unknown = moved_on && reply.outcome != NavOutcome::Unsupported;
        if unknown || reply.outcome == NavOutcome::Stale {
            // This says nothing about the call: ask again at the next place.
            state.follows = true;
            return false;
        }
        state.follows = false;
        if question.by_key {
            self.message = nav::show(editor, reply.kind, reply.outcome);
        }
        hide(editor) || question.by_key
    }
}

/// Hides the signature. Returns whether it showed.
fn hide(editor: &mut EditorState) -> bool {
    let shown = editor.signature_shown();
    editor.set_signature(None);
    shown
}

/// The cursor, or the start of the selected field of a snippet.
fn place_of(editor: &EditorState, modal: &ModalEngine) -> Place {
    let mut place = Place::of_cursor(editor);
    if let Some(selection) = modal.visual_selection_snapshot(editor) {
        place.at = place.at.min(selection.anchor);
    }
    place
}

fn char_before(editor: &EditorState, at: CharIdx) -> Option<char> {
    let before = at.0.checked_sub(1)?;
    editor.active_buffer().rope().get_char(before)
}

/// Letters, digits and blanks open no call in any language, so no server is
/// asked after each of them.
fn may_trigger(ch: char) -> bool {
    !(ch.is_alphanumeric() || ch.is_whitespace() || ch == '_')
}

#[cfg(test)]
#[path = "signature_tests.rs"]
mod tests;
