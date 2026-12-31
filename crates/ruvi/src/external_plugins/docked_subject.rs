//! What the next messages of a docked input are about (`ui/input/subject`,
//! decision 0141): a line over the box, until the plugin changes it or the
//! user drops it with `<BS>` in the empty box.

use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{InputSubject, UiInputSubjectParams};
use ruvi_tui::ui::docked_subject::SubjectLine;

use super::chat_tab::check_text;
use super::docked::{Docked, DockedInput};
use super::invalid;

/// Most characters of a subject's `id`, `label` and `without`.
const MAX_ID: usize = 128;
pub(super) const MAX_LABEL: usize = 12;
const MAX_WITHOUT: usize = 60;
/// A `<BS>` this soon after the last one comes from a key that is held.
const HELD_KEY_GAP: Duration = Duration::from_millis(120);

/// The subject of a box.
#[derive(Clone, Debug)]
pub(crate) struct Subject {
    /// The plugin's name for it.
    pub(crate) id: String,
    pub(crate) line: SubjectLine,
}

impl TryFrom<InputSubject> for Subject {
    type Error = ResponseError;

    fn try_from(asked: InputSubject) -> Result<Self, ResponseError> {
        for text in [&asked.id, &asked.text, &asked.without] {
            check_text(text)?;
        }
        check_label(&asked.label)?;
        let long = |text: &str, most| text.chars().count() > most;
        if asked.id.is_empty() || long(&asked.id, MAX_ID) || long(&asked.without, MAX_WITHOUT) {
            return Err(invalid(format!(
                "a subject has an `id` of 1 to {MAX_ID} characters, and a `without` of at most \
                 {MAX_WITHOUT}"
            )));
        }
        Ok(Self {
            id: asked.id,
            line: SubjectLine {
                label: asked.label,
                text: asked.text,
                without: asked.without,
            },
        })
    }
}

/// Refuses a label that isn't a short word.
pub(super) fn check_label(label: &str) -> Result<(), ResponseError> {
    check_text(label)?;
    if label.chars().count() > MAX_LABEL {
        return Err(invalid(format!(
            "a subject's `label` has at most {MAX_LABEL} characters"
        )));
    }
    Ok(())
}

impl DockedInput {
    /// `<BS>` at `now`. In the empty box it drops the subject, but not when
    /// the key is still held from deleting the text.
    pub(super) fn backspace(&mut self, now: Instant) {
        let last = self.last_backspace.replace(now);
        let held = last.is_some_and(|last| now.duration_since(last) < HELD_KEY_GAP);
        if self.text.text().is_empty() && !held {
            self.subject = None;
        }
        self.text.backspace();
    }
}

impl Docked {
    /// `ui/input/subject`: the line over one of `plugin`'s inputs.
    pub(crate) fn set_subject(
        &mut self,
        editor: &mut EditorState,
        plugin: &str,
        p: UiInputSubjectParams,
    ) -> Result<(), ResponseError> {
        let subject = p.subject.map(Subject::try_from).transpose()?;
        self.own(plugin, p.input)?.subject = subject;
        let _ = self.sync_rows(editor);
        Ok(())
    }
}

#[cfg(test)]
#[path = "docked_subject_tests.rs"]
mod tests;
