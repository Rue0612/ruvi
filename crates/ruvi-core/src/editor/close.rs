//! Closing windows and tabs. A file closes with the last window that shows it
//! (decision 0048), so nothing here loses unsaved changes: closing is refused
//! with [`LayoutError::UnsavedChanges`], and only [`EditorState::close_file`]
//! drops them.

use super::*;

impl EditorState {
    /// Closes the active window, or the active tab when it is the only one
    /// there.
    ///
    /// # Errors
    /// `CannotCloseLastWindow` (`E444`) for the last window of the last tab,
    /// `UnsavedChanges` when its file would close with unsaved changes.
    pub fn close_active_window(&mut self) -> Result<WindowId, LayoutError> {
        if self.active_tab_window_count() == 1 {
            self.close_tab()?;
            return Ok(self.active_window);
        }
        self.refuse_unsaved(&[self.active_window])?;
        self.remove_windows(&[self.active_window]);
        Ok(self.active_window)
    }

    /// Closes all other windows in the active tabpage (`<C-w>o` / `:only`),
    /// returning their IDs.
    ///
    /// # Errors
    /// `UnsavedChanges` when a file would close with unsaved changes; no
    /// window closes then.
    pub fn only_active_window(&mut self) -> Result<Vec<WindowId>, LayoutError> {
        let mut others = self.tab_pages[&self.active_tab].root.window_ids();
        others.retain(|&id| id != self.active_window);
        self.refuse_unsaved(&others)?;
        self.remove_windows(&others);
        Ok(others)
    }

    /// Closes the active tabpage and switches to an adjacent tabpage.
    ///
    /// # Errors
    /// Those of [`Self::close_tab_by_id`].
    pub fn close_tab(&mut self) -> Result<TabId, LayoutError> {
        self.close_tab_by_id(self.active_tab)
    }

    /// Closes tabpage `id` and the files only it shows, and returns the
    /// current tab, which stays the same unless it is the one that closed.
    ///
    /// # Errors
    /// `CannotCloseLastWindow` when `id` is the only tabpage,
    /// `UnsavedChanges` when a file would close with unsaved changes.
    pub fn close_tab_by_id(&mut self, id: TabId) -> Result<TabId, LayoutError> {
        let Some(tab) = self.tab_pages.get(&id) else {
            return Ok(self.active_tab);
        };
        if self.tab_order.len() <= 1 {
            return Err(LayoutError::CannotCloseLastWindow);
        }
        let windows = tab.root.window_ids();
        self.refuse_unsaved(&windows)?;
        self.remove_windows(&windows);
        Ok(self.active_tab)
    }

    /// Closes buffer `id` with every window that shows it, **losing its
    /// unsaved changes** (`:bdelete!`). The last window of all stays, with an
    /// empty buffer.
    pub fn close_file(&mut self, id: BufferId) {
        let mut windows: Vec<WindowId> = self
            .windows
            .values()
            .filter(|win| win.buffer_id == id)
            .map(|win| win.id)
            .collect();
        if windows.len() == self.windows.len() {
            let last = windows
                .iter()
                .position(|&win| win == self.active_window)
                .unwrap_or(0);
            let last = windows.remove(last);
            let empty = self.insert_buffer(Buffer::new());
            self.focus_window(last);
            self.set_active_diff(false);
            self.focus_buffer_in_active_window(empty);
        }
        self.remove_windows(&windows);
        self.drop_buffer(id);
        self.refresh_diff_cache();
    }

    /// Refuses to close `windows` when a file with unsaved changes would close
    /// with them.
    fn refuse_unsaved(&self, windows: &[WindowId]) -> Result<(), LayoutError> {
        let unsaved = windows
            .iter()
            .filter_map(|id| self.windows.get(id))
            .map(|win| win.buffer_id)
            .find(|id| {
                self.buffers.get(id).is_some_and(Buffer::is_dirty)
                    && !self
                        .windows
                        .values()
                        .any(|win| win.buffer_id == *id && !windows.contains(&win.id))
            });
        unsaved.map_or(Ok(()), |id| Err(LayoutError::UnsavedChanges(id)))
    }

    /// Takes `windows` out of their tabs, with the tabs left empty, and closes
    /// the files no window shows any more. Scratch and draft buffers stay:
    /// their owners delete them. At least one other window must be open.
    pub(super) fn remove_windows(&mut self, windows: &[WindowId]) {
        let mut shown = Vec::new();
        for &id in windows {
            let Some(tab_id) = self.tab_of_window(id) else {
                continue;
            };
            let Some(tab) = self.tab_pages.get_mut(&tab_id) else {
                continue;
            };
            if let Ok(next) = tab.root.close_window(id) {
                if tab.active_window == id {
                    tab.active_window = next;
                }
                self.sync_tabs_cache_for(tab_id);
            } else {
                self.remove_empty_tab(tab_id);
            }
            shown.extend(self.windows.remove(&id).map(|win| win.buffer_id));
        }
        if windows.contains(&self.active_window) {
            self.set_active_window(self.tab_pages[&self.active_tab].active_window);
        }
        for id in shown {
            if !self.is_shown(id)
                && !self.is_scratch(id)
                && !self.is_draft(id)
                && self.buffers.get(&id).is_some_and(|buf| !buf.is_dirty())
            {
                self.drop_buffer(id);
            }
        }
        self.refresh_diff_cache();
    }

    /// Takes tab `id` off the tabline. The tab after it becomes the current
    /// one if `id` was, or the one before when it was the last.
    fn remove_empty_tab(&mut self, id: TabId) {
        let Some(pos) = self.tab_order.iter().position(|&tab| tab == id) else {
            return;
        };
        self.tab_order.remove(pos);
        self.tabs.remove(&id);
        self.tab_pages.remove(&id);
        if self.active_tab == id {
            self.active_tab = self.tab_order[pos.min(self.tab_order.len() - 1)];
        }
    }

    /// Forgets buffer `id`, which no window shows.
    pub(super) fn drop_buffer(&mut self, id: BufferId) {
        for win in self.windows.values_mut() {
            if win.alternate_buffer == Some(id) {
                win.alternate_buffer = None;
            }
        }
        self.keep_breakpoints(id);
        if self.buffers.remove(&id).is_some() {
            self.bump_buffers_revision();
        }
        self.unsaved.scratch.remove(&id);
        self.unsaved.drafts.remove(&id);
        self.unsaved.names.remove(&id);
        self.unsaved.views.remove(&id);
        self.unsaved.unseen.remove(&id);
    }
}

#[cfg(test)]
#[path = "close_tests.rs"]
mod tests;
