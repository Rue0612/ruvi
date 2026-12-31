//! Every open file has a tab (decision 0048): opening a file goes to the
//! window that shows it, else gives it a tab of its own.

use super::*;

impl EditorState {
    /// Monotonic revision advanced whenever the set of open buffers or their paths changes.
    #[must_use]
    pub const fn buffers_revision(&self) -> u64 {
        self.buffers_revision
    }

    pub(super) const fn bump_buffers_revision(&mut self) {
        self.buffers_revision = self.buffers_revision.wrapping_add(1);
    }

    /// Opens `path` and takes the user to it, as [`Self::go_to_buffer`] does.
    ///
    /// # Errors
    /// When the file cannot be read; nothing changes then.
    pub fn open_file(&mut self, path: &Path) -> Result<BufferId, IoError> {
        let id = self.open_file_hidden(path)?;
        self.go_to_buffer(id);
        Ok(id)
    }

    /// Opens `path` in a new window of `kind`, as [`Self::open_window`] places
    /// it. In tabs, a file that is already open keeps the tab it has.
    ///
    /// # Errors
    /// When the file cannot be read; no window opens then.
    pub fn open_file_in_window(
        &mut self,
        path: &Path,
        kind: WindowKind,
        axis: SplitAxis,
        place_second: bool,
    ) -> Result<BufferId, IoError> {
        if self.window_placement.mode_for(kind) == WindowOpen::Tab {
            return self.open_file(path);
        }
        let id = self.open_file_hidden(path)?;
        self.split_active(axis, place_second);
        self.focus_buffer_in_active_window(id);
        Ok(id)
    }

    /// Loads `path` into a buffer without showing it in any window (a file an
    /// LSP rename changes). An already open file is returned as it is.
    ///
    /// # Errors
    /// When the file cannot be read.
    pub fn open_file_hidden(&mut self, path: &Path) -> Result<BufferId, IoError> {
        if let Some(id) = self.buffer_of_file(path) {
            return Ok(id);
        }
        let buf = io::load_file(path)?;
        Ok(self.insert_unseen(buf))
    }

    /// [`Self::open_file_hidden`] for `real`, a path that Ruvi already
    /// resolved and checked: a link put there since then is not followed.
    ///
    /// # Errors
    /// [`IoError::Moved`] when a link is in the path now, or when the file
    /// cannot be read.
    pub fn open_real_file_hidden(&mut self, real: &Path) -> Result<BufferId, IoError> {
        let buf = io::load_real_file(real)?;
        // By the file that was opened, not by what the path leads to now.
        let identity = buf.file_identity();
        let mut open = self.buffers.iter();
        let same = open.find(|(_, b)| match identity {
            Some(_) => b.file_identity() == identity,
            None => b.holds_file(real) || b.path().is_some_and(|path| path == real),
        });
        if let Some((&id, _)) = same {
            return Ok(id);
        }
        Ok(self.insert_unseen(buf))
    }

    fn insert_unseen(&mut self, buf: Buffer) -> BufferId {
        let id = self.insert_buffer(buf);
        self.unsaved.unseen.insert(id);
        id
    }

    /// The buffer that holds the file at `path`, under this or another name
    /// of it (a link, a relative path), also when it is not on disk yet.
    #[must_use]
    pub fn buffer_of_file(&self, path: &Path) -> Option<BufferId> {
        let identity = io::file_identity(path);
        self.buffers
            .iter()
            .find(|(_, b)| identity.is_some() && b.file_identity() == identity)
            .or_else(|| self.buffers.iter().find(|(_, b)| io::is_own_file(b, path)))
            .map(|(&id, _)| id)
    }

    /// Takes the user to buffer `id`: to the window that shows it, in this tab
    /// first, or to a tab of its own, which is the preview tab for a file not
    /// changed since it was read. An empty buffer without a name gives its
    /// place instead. Returns `false` when there is no such
    /// buffer.
    pub fn go_to_buffer(&mut self, id: BufferId) -> bool {
        if !self.buffers.contains_key(&id) {
            return false;
        }
        let active = self.active_buffer_id();
        if active == id {
            return true;
        }
        if self.go_to_window_of(id) {
            return true;
        }
        if self.is_blank(active) {
            self.focus_buffer_in_active_window(id);
            if !self.is_shown(active) {
                self.drop_buffer(active);
            }
            self.start_preview(id);
            return true;
        }
        if !self.take_over_preview(id) {
            self.show_in_new_tab(id);
            self.start_preview(id);
        }
        true
    }

    /// Takes the user to buffer `id` like [`Self::go_to_buffer`], but never in
    /// place of an empty buffer.
    pub fn go_to_tab_of(&mut self, id: BufferId) {
        if self.active_buffer_id() != id && !self.go_to_window_of(id) {
            self.show_in_new_tab(id);
        }
    }

    /// Focuses a window that shows buffer `id`. The jump list comes along, so
    /// `<C-o>` goes back to where the user was.
    fn go_to_window_of(&mut self, id: BufferId) -> bool {
        let Some(target) = self.window_of(id) else {
            return false;
        };
        let from = &self.windows[&self.active_window];
        let (jumps, before) = (from.jumplist.clone(), from.buffer_id);
        self.focus_window(target);
        if let Some(win) = self.windows.get_mut(&target) {
            win.jumplist = jumps;
            win.alternate_buffer = Some(before);
        }
        true
    }

    /// The window that shows buffer `id`: in the active tab when there is one,
    /// else in the first tab, the tab's current window before its others.
    fn window_of(&self, id: BufferId) -> Option<WindowId> {
        std::iter::once(&self.active_tab)
            .chain(&self.tab_order)
            .filter_map(|tab| self.tab_pages.get(tab))
            .flat_map(|tab| std::iter::once(tab.active_window).chain(tab.root.window_ids()))
            .find(|win| self.windows.get(win).is_some_and(|w| w.buffer_id == id))
    }

    /// Shows buffer `id` in a new tab after the current one and goes there.
    pub(super) fn show_in_new_tab(&mut self, id: BufferId) {
        let from = self.active_tab;
        let win_id = self.new_window_of(id);
        let before = &self.windows[&self.active_window];
        let (jumps, before) = (before.jumplist.clone(), before.buffer_id);
        if let Some(win) = self.windows.get_mut(&win_id) {
            win.jumplist = jumps;
            win.alternate_buffer = Some(before);
        }
        let tab = self.insert_tab_after_active(win_id);
        if let Some(page) = self.tab_pages.get_mut(&tab) {
            page.opened_from = Some(from);
        }
    }

    /// Gives every buffer with unsaved changes that no window shows a tab at
    /// the end of the tabline, without going there: unsaved work is never out
    /// of sight. Returns whether there was one.
    pub fn show_hidden_changes(&mut self) -> bool {
        let hidden: Vec<BufferId> = self
            .buffers
            .iter()
            .filter(|(id, buf)| buf.is_dirty() && !self.is_shown(**id))
            .map(|(&id, _)| id)
            .collect();
        for &id in &hidden {
            let win_id = self.new_window_of(id);
            let _ = self.insert_tab_at(self.tab_order.len(), win_id);
        }
        !hidden.is_empty()
    }

    /// Creates a window that shows buffer `id` from its start, in no tab yet.
    fn new_window_of(&mut self, id: BufferId) -> WindowId {
        self.unsaved.unseen.remove(&id);
        let win_id = WindowId(self.next_window_id);
        self.next_window_id = self.next_window_id.saturating_add(1);
        let viewport = self.windows[&self.active_window].viewport;
        let mut win = WindowState::new(win_id, id, self.default_options.clone(), viewport);
        rebuild_window_display_map(&mut win, &self.buffers[&id]);
        self.windows.insert(win_id, win);
        win_id
    }

    /// Adds `buf` to the open buffers.
    pub(super) fn insert_buffer(&mut self, mut buf: Buffer) -> BufferId {
        let id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        self.restore_breakpoints(&mut buf);
        self.buffers.insert(id, buf);
        self.bump_buffers_revision();
        id
    }

    /// Whether a window shows buffer `id`.
    pub(super) fn is_shown(&self, id: BufferId) -> bool {
        self.windows.values().any(|win| win.buffer_id == id)
    }

    /// Whether buffer `id` is the empty one without a name of a new tab, still
    /// untouched.
    fn is_blank(&self, id: BufferId) -> bool {
        !self.is_scratch(id)
            && !self.is_draft(id)
            && self.buffers.get(&id).is_some_and(|buf| {
                buf.path().is_none()
                    && !buf.is_dirty()
                    && !buf.readonly()
                    && buf.len_bytes() == 0
                    && buf.version() == BufferVersion(0)
            })
    }
}

#[cfg(test)]
#[path = "open_files_tests.rs"]
mod tests;
