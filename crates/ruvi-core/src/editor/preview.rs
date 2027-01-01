//! The preview tab (decision 0048): a file the user only looks at shares one
//! tab, which the next such file takes over. Editing or pinning the file
//! makes the tab a normal one.

use super::*;

impl EditorState {
    /// Whether buffer `id` is the file in the preview tab: the last one opened
    /// to be looked at, not edited since it was read and not pinned.
    #[must_use]
    pub fn is_preview(&self, id: BufferId) -> bool {
        self.unsaved.preview == Some(id) && self.is_as_read(id)
    }

    /// Makes the file of buffer `id` keep its tab, also when old files close
    /// ([`Self::close_old_files`]). Returns `false` when it was not the preview.
    pub fn pin(&mut self, id: BufferId) -> bool {
        self.unsaved.kept.insert(id);
        let was_preview = self.is_preview(id);
        if was_preview {
            self.unsaved.preview = None;
        }
        was_preview
    }

    /// Whether buffer `id` is a file nothing has changed since it was read.
    fn is_as_read(&self, id: BufferId) -> bool {
        !self.is_scratch(id)
            && !self.is_draft(id)
            && self.buffers.get(&id).is_some_and(|buf| {
                buf.path().is_some() && !buf.is_dirty() && buf.version() == BufferVersion(0)
            })
    }

    /// Makes the file of buffer `id`, just opened in a tab, the preview. A
    /// buffer that cannot be one leaves the preview as it is.
    pub(super) fn start_preview(&mut self, id: BufferId) {
        if self.is_as_read(id) {
            self.unsaved.preview = Some(id);
        }
    }

    /// Shows buffer `id` in the place of the preview tab, closing the file
    /// there, and goes to it. Returns `false` when there is no preview tab to
    /// take over, or `id` is not a file to be looked at.
    pub(super) fn take_over_preview(&mut self, id: BufferId) -> bool {
        if !self.is_as_read(id) {
            return false;
        }
        let Some((old_window, old_tab)) = self.preview_window() else {
            return false;
        };
        let Some(position) = self.tab_order.iter().position(|&tab| tab == old_tab) else {
            return false;
        };
        let opened_from = self.tab_opened_from(old_tab);
        let from = self.active_tab;
        // A new tab, not the old one with another file, so that what is kept
        // per tab (a plugin's root) is not carried over to the new file.
        self.show_in_new_tab(id);
        let new_tab = self.active_tab;
        self.remove_windows(&[old_window]);
        self.tab_order.retain(|&tab| tab != new_tab);
        self.tab_order
            .insert(position.min(self.tab_order.len()), new_tab);
        if from == old_tab
            && let Some(page) = self.tab_pages.get_mut(&new_tab)
        {
            page.opened_from = opened_from;
        }
        self.unsaved.preview = Some(id);
        true
    }

    /// The window and tab of the preview, when it is the only window of its
    /// tab and no other window shows the file.
    fn preview_window(&self) -> Option<(WindowId, TabId)> {
        let id = self.unsaved.preview.filter(|&id| self.is_preview(id))?;
        let mut showing = self.windows.values().filter(|win| win.buffer_id == id);
        let window = showing.next()?.id;
        if showing.next().is_some() {
            return None;
        }
        let tab = self.tab_of_window(window)?;
        (self.tab_pages[&tab].root.window_ids().len() == 1).then_some((window, tab))
    }
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod tests;
