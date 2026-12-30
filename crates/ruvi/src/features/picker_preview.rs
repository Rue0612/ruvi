//! The text of the selected file, beside or under the list.

use std::time::{Duration, Instant};

use ruvi_core::editor::EditorState;

use super::Picker;
use crate::config::PickerLayout;

impl Picker {
    /// Uses `layout` from the next draw on (`picker_layout`).
    pub(crate) fn set_layout(&mut self, layout: PickerLayout) {
        self.layout = layout;
        self.preview.clear();
    }

    /// Takes what the background work found and follows the selection with the
    /// preview. Returns whether the screen changed.
    pub(crate) fn tick(&mut self, editor: &EditorState, now: Instant) -> bool {
        let changed = self.poll();
        // Without a preview, no file is read because it is selected.
        let source = self.source.as_deref();
        let source = source.filter(|_| self.layout != PickerLayout::Palette);
        let subject = source.and_then(|source| source.preview(self.selected));
        changed | self.preview.show(&self.root, subject, editor, now)
    }

    /// The time until the next [`Self::tick`] that a file being read needs.
    pub(crate) fn preview_wait(&self, now: Instant) -> Option<Duration> {
        self.preview.wait(now)
    }
}

#[cfg(test)]
#[path = "picker_preview_tests.rs"]
mod tests;
