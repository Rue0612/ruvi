//! Closing the files used longest ago once many are open (`max_file_tabs`,
//! decision 0158).

use super::*;

impl EditorState {
    /// Closes the tabs of the files used longest ago until at most `max` tabs
    /// of files are open. Returns whether one closed.
    ///
    /// A tab stays, even if more than `max` are left, when it is the current
    /// one, when the user keeps its file ([`Self::pin`]), when it shows more
    /// than one window, and when closing could lose something: the file has
    /// unsaved changes, or the disk no longer has its text.
    pub fn close_old_files(&mut self, max: usize) -> bool {
        let files: Vec<TabId> = self
            .tab_order
            .iter()
            .copied()
            .filter(|&tab| self.shows_file(tab))
            .collect();
        let mut extra = files.len().saturating_sub(max);
        if extra == 0 {
            return false;
        }
        let mut old: Vec<(TabId, BufferId)> = files
            .into_iter()
            .filter(|&tab| tab != self.active_tab)
            .filter_map(|tab| Some((tab, self.file_that_may_close(tab)?)))
            .collect();
        old.sort_by_key(|&(tab, _)| std::cmp::Reverse(self.last_visit(tab)));
        let mut closed = false;
        for (tab, file) in old {
            if extra == 0 {
                break;
            }
            // Last, because it reads the file.
            let on_disk = self
                .buffers
                .get(&file)
                .is_some_and(Buffer::is_file_unchanged);
            if on_disk && self.close_tab_by_id(tab).is_ok() {
                extra -= 1;
                closed = true;
            }
        }
        closed
    }

    /// Whether a window of `tab` shows a file the user opened.
    fn shows_file(&self, tab: TabId) -> bool {
        let windows = self.tab_pages[&tab].root.window_ids();
        windows
            .iter()
            .any(|win| self.is_file(self.windows[win].buffer_id))
    }

    fn is_file(&self, id: BufferId) -> bool {
        !self.is_scratch(id) && !self.is_draft(id) && self.buffers[&id].path().is_some()
    }

    /// The file of `tab`, when it is all that closes with the tab.
    fn file_that_may_close(&self, tab: TabId) -> Option<BufferId> {
        let windows = self.tab_pages[&tab].root.window_ids();
        let &[window] = windows.as_slice() else {
            return None;
        };
        let id = self.windows[&window].buffer_id;
        let may = !self.unsaved.kept.contains(&id) && !self.buffers[&id].is_dirty();
        may.then_some(id)
    }

    /// How many windows were used after `tab`. One never visited is the oldest.
    fn last_visit(&self, tab: TabId) -> usize {
        let root = &self.tab_pages[&tab].root;
        let recent = self.recent_windows();
        recent
            .iter()
            .position(|&win| root.contains_window(win))
            .unwrap_or(recent.len())
    }
}

#[cfg(test)]
#[path = "close_old_tests.rs"]
mod tests;
