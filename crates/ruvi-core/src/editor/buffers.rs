//! Opening, switching, saving and closing buffers, committing edits to them,
//! and undo/redo.

use super::scratch::DRAFT_WRITE_ERROR;
use super::*;

impl EditorState {
    /// Opens `path` (deduplicating symlinks/hardlinks via `(dev, ino)` when the file exists)
    /// and focuses it in the active window.
    pub fn open_file(&mut self, path: &Path) -> Result<BufferId, IoError> {
        if let Ok(identity) = io::file_identity(path)
            && let Some((&existing_id, _)) = self
                .buffers
                .iter()
                .find(|(_, b)| b.file_identity() == Some(identity))
        {
            self.focus_buffer_in_active_window(existing_id);
            return Ok(existing_id);
        }

        let buf = io::load_file(path)?;
        Ok(self.insert_and_focus_buffer(buf))
    }

    /// Loads `path` into a buffer without showing it in any window (a file an
    /// LSP rename changes). An already open file is returned as it is.
    pub fn open_file_hidden(&mut self, path: &Path) -> Result<BufferId, IoError> {
        if let Ok(identity) = io::file_identity(path)
            && let Some((&existing_id, _)) = self
                .buffers
                .iter()
                .find(|(_, b)| b.file_identity() == Some(identity))
        {
            return Ok(existing_id);
        }
        let buf = io::load_file(path)?;
        let id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        self.buffers.insert(id, buf);
        self.unsaved.unseen.insert(id);
        Ok(id)
    }

    /// Whether buffer `id` holds nothing of the user's: it was loaded by
    /// [`Self::open_file_hidden`], no window has shown it since, and it has
    /// no unsaved change.
    #[must_use]
    pub fn is_untouched(&self, id: BufferId) -> bool {
        self.unsaved.unseen.contains(&id) && self.buffers.get(&id).is_some_and(|b| !b.is_dirty())
    }

    /// Loads raw bytes (e.g. from piped `stdin`) into a buffer and focuses it.
    pub fn open_bytes(&mut self, bytes: &[u8], path: Option<PathBuf>) -> BufferId {
        let mut buf = io::load_bytes(bytes);
        buf.set_path(path);
        self.insert_and_focus_buffer(buf)
    }

    /// Creates a new buffer from text, focuses it, and returns its [`BufferId`].
    pub fn open_text(&mut self, text: &str, path: Option<PathBuf>) -> BufferId {
        let mut buf = Buffer::from_text(text);
        buf.set_path(path);
        buf.mark_saved();
        self.insert_and_focus_buffer(buf)
    }

    /// Switches the active window to an existing [`BufferId`] if it exists.
    pub fn switch_buffer(&mut self, id: BufferId) -> bool {
        if !self.buffers.contains_key(&id) {
            return false;
        }
        self.focus_buffer_in_active_window(id);
        true
    }

    /// Cycles the active window to the next open buffer in ID order (`:bnext`).
    pub fn next_buffer(&mut self) -> BufferId {
        let cur = self.active_buffer_id();
        let ids: Vec<BufferId> = self.listed_buffer_ids().collect();
        if ids.is_empty() {
            return cur;
        }
        let pos = ids.iter().position(|&id| id == cur).unwrap_or(0);
        let next_id = ids[(pos + 1) % ids.len()];
        self.focus_buffer_in_active_window(next_id);
        next_id
    }

    /// Cycles the active window to the previous open buffer in ID order (`:bprev`).
    pub fn prev_buffer(&mut self) -> BufferId {
        let cur = self.active_buffer_id();
        let ids: Vec<BufferId> = self.listed_buffer_ids().collect();
        if ids.is_empty() {
            return cur;
        }
        let pos = ids.iter().position(|&id| id == cur).unwrap_or(0);
        let prev_id = ids[(pos + ids.len() - 1) % ids.len()];
        self.focus_buffer_in_active_window(prev_id);
        prev_id
    }

    /// Deletes buffer `id` while preserving open splits and tabs (`:bdelete`).
    ///
    /// Refuses dirty buffers unless `force` is `true`. Any windows displaying `id`
    /// switch to another open buffer (or a fresh scratch buffer if `id` was the last buffer).
    pub fn delete_buffer(&mut self, id: BufferId, force: bool) -> Result<(), IoError> {
        let Some(buf) = self.buffers.get(&id) else {
            return Err(IoError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "E516: No buffers were deleted",
            )));
        };
        if !force && buf.is_dirty() {
            return Err(IoError::Io(std::io::Error::other(
                "E89: No write since last change for buffer (add ! to override)",
            )));
        }

        let fallback_id = if let Some(&other_id) = self.buffers.keys().find(|&&bid| bid != id) {
            other_id
        } else {
            let new_id = BufferId(self.next_buffer_id);
            self.next_buffer_id = self.next_buffer_id.saturating_add(1);
            self.buffers.insert(new_id, Buffer::new());
            new_id
        };

        for win in self.windows.values_mut() {
            if win.alternate_buffer == Some(id) {
                win.alternate_buffer = None;
            }
            if win.buffer_id == id {
                let replacement = win
                    .alternate_buffer
                    .filter(|&alt| alt != id && self.buffers.contains_key(&alt))
                    .unwrap_or(fallback_id);
                win.buffer_id = replacement;
                self.unsaved.unseen.remove(&replacement);
                win.cursor = CharIdx(0);
                win.top_visual_row = VisualRow(0);
                win.left_col = DisplayCol(0);
                if let Some(target_buf) = self.buffers.get(&replacement) {
                    rebuild_window_display_map(win, target_buf);
                    ensure_cursor_visible_in_window(win, target_buf);
                }
            }
        }

        self.buffers.remove(&id);
        self.unsaved.scratch.remove(&id);
        self.unsaved.drafts.remove(&id);
        self.unsaved.names.remove(&id);
        self.unsaved.views.remove(&id);
        self.unsaved.unseen.remove(&id);
        self.refresh_diff_cache();
        Ok(())
    }

    /// Reloads buffer `id` from its bound disk path (`:e!` / `autoread`).
    ///
    /// Returns `Ok(false)` if `id` does not exist or has no bound path.
    pub fn reload_buffer_from_disk(&mut self, id: BufferId) -> Result<bool, IoError> {
        let Some(path) = self.buffers.get(&id).and_then(|b| b.path()).cloned() else {
            return Ok(false);
        };
        let reloaded = io::load_file(&path)?;
        if let Some(buf) = self.buffers.get_mut(&id) {
            buf.replace_from_disk(reloaded);
        }
        self.sync_windows_for_buffer(id, BufferEdits::Reset);
        self.refresh_diff_cache();
        Ok(true)
    }

    /// Updates open buffer path and file identity when a file is renamed on disk.
    pub fn rename_open_buffer_path(&mut self, old_path: &Path, new_path: &Path) {
        let new_identity = io::file_identity(new_path).ok();
        for buf in self.buffers.values_mut() {
            if buf.path().is_some_and(|p| p == old_path) {
                buf.set_path(Some(new_path.to_path_buf()));
                buf.set_file_identity(new_identity);
            }
        }
        for gm in self.global_marks.values_mut() {
            if gm.path.as_deref() == Some(old_path) {
                gm.path = Some(new_path.to_path_buf());
            }
        }
    }

    /// Saves the active buffer atomically to `path` (or its bound path if `None`).
    pub fn save_active(&mut self, path: Option<&Path>, force: bool) -> Result<PathBuf, IoError> {
        let bid = self.active_buffer_id();
        if self.unsaved.scratch.contains(&bid) {
            return Err(IoError::Io(std::io::Error::other(
                "E382: Cannot write, this is a scratch buffer",
            )));
        }
        if self.unsaved.drafts.contains(&bid) {
            return Err(IoError::Io(std::io::Error::other(DRAFT_WRITE_ERROR)));
        }
        if let Some(path) = path.filter(|path| self.open_elsewhere(bid, path)) {
            return Err(IoError::OpenElsewhere(path.to_path_buf()));
        }
        let buf = self
            .buffers
            .get_mut(&bid)
            .expect("active buffer must exist");
        io::save_file(buf, path, force)
    }

    /// Whether `path` is the file of a buffer other than `bid`, and not also
    /// of `bid` itself. Writing there would change it under that buffer.
    fn open_elsewhere(&self, bid: BufferId, path: &Path) -> bool {
        !io::is_own_file(&self.buffers[&bid], path)
            && self
                .buffers
                .iter()
                .any(|(&id, other)| id != bid && io::is_own_file(other, path))
    }

    /// Commits a [`Transaction`] to the active buffer, updates the cursor, and syncs
    /// the active window's [`DisplayMap`] and scroll offset.
    pub fn commit_active(&mut self, tx: Transaction) -> Result<Vec<InputEdit>, TxError> {
        let bid = self.active_buffer_id();
        self.commit_buffer(bid, tx)
    }

    /// Commits a [`Transaction`] to `buffer_id` and updates affected windows.
    pub fn commit_buffer(
        &mut self,
        buffer_id: BufferId,
        tx: Transaction,
    ) -> Result<Vec<InputEdit>, TxError> {
        if self.unsaved.scratch.contains(&buffer_id) {
            return Err(TxError::NotModifiable);
        }
        self.commit_buffer_unchecked(buffer_id, tx)
    }

    /// [`Self::commit_buffer`] without the scratch-buffer check.
    pub(super) fn commit_buffer_unchecked(
        &mut self,
        buffer_id: BufferId,
        tx: Transaction,
    ) -> Result<Vec<InputEdit>, TxError> {
        let mut tx = tx;
        if let Some((origin_buffer, origin)) = self.undo_origin
            && origin_buffer == buffer_id
        {
            // Only the command's first change starts where the command
            // started; later undo blocks (e.g. after a cursor move in Insert
            // mode) keep their own starting cursor, as in Neovim.
            tx.cursor_before = Some(origin);
            self.undo_origin = None;
        }
        let cursor_after = tx.cursor_after;
        let edits = {
            let buf = self
                .buffers
                .get_mut(&buffer_id)
                .ok_or(TxError::OutOfBounds { offset: 0, len: 0 })?;
            buf.commit(tx)?
        };

        let old_top = self.windows[&self.active_window].top_visual_row;
        let active_wid = self.active_window;
        let max_char = self.buffers[&buffer_id].len_chars();
        if let Some(win) = self.windows.get_mut(&active_wid)
            && win.buffer_id == buffer_id
            && let Some(c) = cursor_after
        {
            win.cursor = CharIdx(c.0.min(max_char));
        }

        self.sync_windows_for_buffer(buffer_id, BufferEdits::Incremental(&edits));
        if self.windows[&self.active_window].buffer_id == buffer_id {
            self.sync_scrollbind_from_active(old_top);
        }
        self.refresh_diff_cache();
        self.keep_draft_clean(buffer_id);
        Ok(edits)
    }

    /// Marks the active window's cursor as the start of a user command.
    ///
    /// The next change committed to the active buffer before
    /// [`EditorState::clear_undo_origin`] records this position as its undo
    /// cursor, so undo returns the cursor to where the command started
    /// (Neovim 0.13 `undo`), not to where the change happened.
    pub fn set_undo_origin(&mut self) {
        self.undo_origin = Some((self.active_buffer_id(), self.cursor()));
    }

    /// Ends the command started by [`EditorState::set_undo_origin`].
    pub const fn clear_undo_origin(&mut self) {
        self.undo_origin = None;
    }

    /// Undoes the latest entry on the active buffer and updates cursor/display map.
    pub fn undo_active(&mut self) -> Result<Option<UndoOutcome>, TxError> {
        let old_top = self.windows[&self.active_window].top_visual_row;
        let bid = self.active_buffer_id();
        if self.unsaved.scratch.contains(&bid) {
            return Err(TxError::NotModifiable);
        }
        let outcome = {
            let buf = self
                .buffers
                .get_mut(&bid)
                .expect("active buffer must exist");
            buf.undo()?
        };
        if let Some(ref out) = outcome {
            let max_char = self.buffers[&bid].len_chars();
            if let Some(c) = out.cursor
                && let Some(win) = self.windows.get_mut(&self.active_window)
            {
                win.cursor = CharIdx(c.0.min(max_char));
            }
            self.sync_windows_for_buffer(bid, BufferEdits::Incremental(&out.input_edits));
            self.sync_scrollbind_from_active(old_top);
            self.refresh_diff_cache();
        }
        self.keep_draft_clean(bid);
        Ok(outcome)
    }

    /// Redoes the latest undone entry on the active buffer and updates cursor/display map.
    pub fn redo_active(&mut self) -> Result<Option<UndoOutcome>, TxError> {
        let old_top = self.windows[&self.active_window].top_visual_row;
        let bid = self.active_buffer_id();
        if self.unsaved.scratch.contains(&bid) {
            return Err(TxError::NotModifiable);
        }
        let outcome = {
            let buf = self
                .buffers
                .get_mut(&bid)
                .expect("active buffer must exist");
            buf.redo()?
        };
        if let Some(ref out) = outcome {
            let max_char = self.buffers[&bid].len_chars();
            if let Some(c) = out.cursor
                && let Some(win) = self.windows.get_mut(&self.active_window)
            {
                win.cursor = CharIdx(c.0.min(max_char));
            }
            self.sync_windows_for_buffer(bid, BufferEdits::Incremental(&out.input_edits));
            self.sync_scrollbind_from_active(old_top);
            self.refresh_diff_cache();
        }
        self.keep_draft_clean(bid);
        Ok(outcome)
    }

    /// Allocates a new [`crate::tx::UndoGroupId`] on the active buffer.
    pub fn next_active_undo_group_id(&mut self) -> crate::tx::UndoGroupId {
        let bid = self.active_buffer_id();
        self.buffers
            .get_mut(&bid)
            .expect("active buffer must exist")
            .next_undo_group_id()
    }

    pub(super) fn insert_and_focus_buffer(&mut self, buf: Buffer) -> BufferId {
        let can_replace_initial_scratch = self.buffers.len() == 1 && {
            let only_id = *self.buffers.keys().next().unwrap();
            let only = &self.buffers[&only_id];
            only.path().is_none()
                && !only.is_dirty()
                && only.len_bytes() == 0
                && only.version() == BufferVersion(0)
        };

        let old_scratch_id = if can_replace_initial_scratch {
            Some(*self.buffers.keys().next().unwrap())
        } else {
            None
        };

        let new_id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        self.buffers.insert(new_id, buf);
        self.focus_buffer_in_active_window(new_id);

        if let Some(old_id) = old_scratch_id {
            let referenced_elsewhere = self.windows.values().any(|w| w.buffer_id == old_id);
            if !referenced_elsewhere {
                self.buffers.remove(&old_id);
                for win in self.windows.values_mut() {
                    if win.alternate_buffer == Some(old_id) {
                        win.alternate_buffer = None;
                    }
                }
            }
        }

        new_id
    }

    pub(super) fn focus_buffer_in_active_window(&mut self, buffer_id: BufferId) {
        let old_top = self.windows[&self.active_window].top_visual_row;
        let win = self.windows.get_mut(&self.active_window).unwrap();
        let buf = &self.buffers[&buffer_id];
        self.unsaved.unseen.remove(&buffer_id);
        if win.buffer_id == buffer_id {
            win.cursor = CharIdx(win.cursor.0.min(buf.len_chars()));
        } else {
            if self.buffers.contains_key(&win.buffer_id) {
                win.alternate_buffer = Some(win.buffer_id);
            }
            win.buffer_id = buffer_id;
            win.restore_gutter(&self.default_options);
            win.cursor = CharIdx(0);
            win.top_visual_row = VisualRow(0);
            win.left_col = DisplayCol(0);
        }
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
        self.sync_scrollbind_from_active(old_top);
        self.refresh_diff_cache();
    }

    pub(super) fn sync_windows_for_buffer(&mut self, buffer_id: BufferId, edits: BufferEdits<'_>) {
        let Some(buf) = self.buffers.get(&buffer_id) else {
            return;
        };
        let max_char = buf.len_chars();
        let line_count = buf.len_lines();
        for win in self.windows.values_mut() {
            if win.buffer_id == buffer_id {
                win.cursor = CharIdx(win.cursor.0.min(max_char));
                if !win.closed_folds.is_empty() {
                    let changed = if win.folds_buffer_version == win.cached_version {
                        shift_closed_folds(&mut win.closed_folds, edits, line_count)
                    } else {
                        win.closed_folds.clear();
                        true
                    };
                    if changed {
                        win.fold_version += 1;
                    }
                }
                win.folds_buffer_version = buf.version();
                rebuild_window_display_map_with_edits(win, buf, Some(edits));
                ensure_cursor_visible_in_window(win, buf);
            }
        }
    }

    pub(super) fn sync_tabs_cache_for(&mut self, tab_id: TabId) {
        if let Some(tp) = self.tab_pages.get(&tab_id) {
            self.tabs.insert(tab_id, tp.root.window_ids());
        }
    }
}
