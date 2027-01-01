//! Opening, switching, saving and closing buffers, committing edits to them,
//! and undo/redo.

use super::follow_text::Place;
use super::scratch::DRAFT_WRITE_ERROR;
use super::*;
use crate::buffer::UndoStep;
use crate::io::WriteAs;
use crate::path_util::moved_path;

impl EditorState {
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

    /// Shows buffer `id` in the active window, in place of the one there, for
    /// the owner of a window that shows several buffers (a review, a map).
    /// To take the user to a file, use [`Self::go_to_buffer`].
    pub fn switch_buffer(&mut self, id: BufferId) -> bool {
        if !self.buffers.contains_key(&id) {
            return false;
        }
        self.focus_buffer_in_active_window(id);
        true
    }

    /// Deletes buffer `id` but keeps the windows that show it: they go back to
    /// the buffer they showed before when nothing else shows it, or to an
    /// empty one. To close a file with its windows, use [`Self::close_file`].
    ///
    /// Refuses dirty buffers unless `force` is `true`.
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

        let showing: Vec<WindowId> = self
            .windows
            .values()
            .filter(|win| win.buffer_id == id)
            .map(|win| win.id)
            .collect();
        for win_id in showing {
            let replacement = self.windows[&win_id]
                .alternate_buffer
                .filter(|&alt| alt != id && self.buffers.contains_key(&alt) && !self.is_shown(alt))
                .unwrap_or_else(|| self.insert_buffer(Buffer::new()));
            self.unsaved.unseen.remove(&replacement);
            let buf = &self.buffers[&replacement];
            if let Some(win) = self.windows.get_mut(&win_id) {
                win.buffer_id = replacement;
                win.cursor = CharIdx(0);
                win.top_visual_row = VisualRow(0);
                win.left_col = DisplayCol(0);
                rebuild_window_display_map(win, buf);
                ensure_cursor_visible_in_window(win, buf);
            }
        }
        self.drop_buffer(id);
        self.refresh_diff_cache();
        Ok(())
    }

    /// Reloads buffer `id` from its bound disk path (`:e!`).
    ///
    /// Returns `Ok(false)` if `id` does not exist or has no bound path.
    pub fn reload_buffer_from_disk(&mut self, id: BufferId) -> Result<bool, IoError> {
        let Some(path) = self.buffers.get(&id).and_then(|b| b.path()).cloned() else {
            return Ok(false);
        };
        let reloaded = io::load_file(&path)?;
        self.take_reloaded(id, reloaded);
        Ok(true)
    }

    /// Reloads buffer `id` from the file it was read from, without the user
    /// asking (`autoread`, a finished review).
    ///
    /// # Errors
    /// [`IoError::Moved`] when the path leads to another file now, or when
    /// the file cannot be read. The buffer stays as it is.
    pub fn reload_same_file(&mut self, id: BufferId) -> Result<bool, IoError> {
        let Some(buf) = self.buffers.get(&id) else {
            return Ok(false);
        };
        let Some(real) = buf.same_real_path()? else {
            return Ok(false);
        };
        let reloaded = io::load_real_file(real)?;
        self.take_reloaded(id, reloaded);
        Ok(true)
    }

    fn take_reloaded(&mut self, id: BufferId, reloaded: Buffer) {
        let places = self.places(id, None);
        let cursor = (self.active_buffer_id() == id).then(|| self.cursor());
        let Some(buf) = self.buffers.get_mut(&id) else {
            return;
        };
        match buf.replace_from_disk(reloaded, cursor) {
            Some(edits) => self.sync_windows_with(id, &edits, &places),
            None => self.sync_windows_for_buffer(id, BufferEdits::Reset),
        }
        self.invalidate_diff_cache_for_buffer(id);
    }

    /// Updates open buffer paths and file identities when a file, or a folder
    /// that they are in, is renamed on disk.
    pub fn rename_open_buffer_path(&mut self, old_path: &Path, new_path: &Path) {
        let moved = |path: &Path| moved_path(path, old_path, new_path);
        for buf in self.buffers.values_mut() {
            if let Some(path) = buf.path().and_then(|path| moved(path)) {
                buf.set_file_identity(io::file_identity(&path));
                buf.set_path(Some(path));
            }
        }
        self.closed_breakpoints = std::mem::take(&mut self.closed_breakpoints)
            .into_iter()
            .map(|(path, points)| (moved(&path).unwrap_or(path), points))
            .collect();
        for gm in self.global_marks.values_mut() {
            if let Some(path) = gm.path.as_deref().and_then(moved) {
                gm.path = Some(path);
            }
        }
    }

    /// Saves the active buffer atomically to `path` (or its bound path if `None`).
    pub fn save_active(&mut self, path: Option<&Path>, force: bool) -> Result<PathBuf, IoError> {
        self.save_buffer(self.active_buffer_id(), path, force)
    }

    /// Saves buffer `bid` atomically to `path` (or its bound path if `None`).
    ///
    /// # Errors
    /// Why it was not saved; nothing changed then.
    pub fn save_buffer(
        &mut self,
        bid: BufferId,
        path: Option<&Path>,
        force: bool,
    ) -> Result<PathBuf, IoError> {
        self.write_buffer(bid, path, force, WriteAs::Copy)
    }

    /// Saves the active buffer to `path` and goes on in that file (`:saveas`).
    ///
    /// # Errors
    /// Why it was not saved; the buffer keeps its file then.
    pub fn save_active_as(&mut self, path: &Path, force: bool) -> Result<PathBuf, IoError> {
        let bid = self.active_buffer_id();
        let saved = self.write_buffer(bid, Some(path), force, WriteAs::NewName)?;
        let path = self.buffers[&bid].path().cloned();
        let marks = self.global_marks.values_mut();
        for mark in marks.filter(|mark| mark.buffer_id == Some(bid)) {
            mark.path.clone_from(&path);
        }
        Ok(saved)
    }

    pub(super) fn write_buffer(
        &mut self,
        bid: BufferId,
        path: Option<&Path>,
        force: bool,
        write_as: WriteAs,
    ) -> Result<PathBuf, IoError> {
        if self.unsaved.scratch.contains(&bid) {
            return Err(IoError::Io(std::io::Error::other(
                "E382: Cannot write, this is a scratch buffer",
            )));
        }
        if self.unsaved.drafts.contains(&bid) {
            if path.is_none() && self.return_draft(bid) {
                return Ok(self.unsaved_name(bid).unwrap_or_default().into());
            }
            return Err(IoError::Io(std::io::Error::other(DRAFT_WRITE_ERROR)));
        }
        if let Some(path) = path.filter(|path| self.open_elsewhere(bid, path)) {
            return Err(IoError::OpenElsewhere(path.to_path_buf()));
        }
        let places = self.places(bid, None);
        let buf = self.buffers.get_mut(&bid).ok_or(IoError::NoFileName)?;
        let (path, edits) = io::save_and_complete(buf, path, force, write_as)?;
        if !edits.is_empty() {
            self.sync_windows_with(bid, &edits, &places);
            self.invalidate_diff_cache_for_buffer(bid);
        }
        Ok(path)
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

    /// Commits an edit that the user makes to the lines of the active buffer,
    /// updates the cursor, and syncs the active window's [`DisplayMap`] and
    /// scroll offset. The edit keeps the file's last line break
    /// ([`crate::tx::ChangeSet::keeping_lines`]); [`Self::commit_buffer`] changes exactly
    /// the bytes it is given.
    pub fn commit_active(&mut self, mut tx: Transaction) -> Result<Vec<InputEdit>, TxError> {
        let bid = self.active_buffer_id();
        tx.changes = tx.changes.keeping_lines(self.active_buffer().rope());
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
        let places = self.places(buffer_id, Some(self.active_window));
        let edits = {
            let buf = self
                .buffers
                .get_mut(&buffer_id)
                .ok_or(TxError::OutOfBounds { offset: 0, len: 0 })?;
            buf.commit(tx)?
        };

        let old_top = self.windows[&self.active_window].top_visual_row;
        let active_wid = self.active_window;
        let max_char = self.buffers[&buffer_id].text_end().0;
        if let Some(win) = self.windows.get_mut(&active_wid)
            && win.buffer_id == buffer_id
            && let Some(c) = cursor_after
        {
            win.cursor = CharIdx(c.0.min(max_char));
        }

        self.sync_windows_with(buffer_id, &edits, &places);
        self.invalidate_diff_cache_for_buffer(buffer_id);
        if self.windows[&self.active_window].buffer_id == buffer_id {
            self.sync_scrollbind_from_active(old_top);
        }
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
        let places = self.places(bid, Some(self.active_window));
        let outcome = {
            let buf = self
                .buffers
                .get_mut(&bid)
                .expect("active buffer must exist");
            buf.undo()?
        };
        if let Some(ref out) = outcome {
            let max_char = self.buffers[&bid].text_end().0;
            if let Some(c) = out.cursor
                && let Some(win) = self.windows.get_mut(&self.active_window)
            {
                win.cursor = CharIdx(c.0.min(max_char));
            }
            self.sync_windows_with(bid, &out.input_edits, &places);
            self.invalidate_diff_cache_for_buffer(bid);
            self.sync_scrollbind_from_active(old_top);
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
        let places = self.places(bid, Some(self.active_window));
        let outcome = {
            let buf = self
                .buffers
                .get_mut(&bid)
                .expect("active buffer must exist");
            buf.redo()?
        };
        if let Some(ref out) = outcome {
            let max_char = self.buffers[&bid].text_end().0;
            if let Some(c) = out.cursor
                && let Some(win) = self.windows.get_mut(&self.active_window)
            {
                win.cursor = CharIdx(c.0.min(max_char));
            }
            self.sync_windows_with(bid, &out.input_edits, &places);
            self.invalidate_diff_cache_for_buffer(bid);
            self.sync_scrollbind_from_active(old_top);
        }
        self.keep_draft_clean(bid);
        Ok(outcome)
    }

    /// Undoes and redoes until the active buffer has the text that change
    /// `number` left ([`Buffer::change_number`]).
    pub fn go_to_change(&mut self, number: u64) -> Result<(), TxError> {
        let id = self.active_buffer_id();
        let next = |buffer: &mut Buffer| buffer.step_to_change(number);
        while let Some(step) = self.buffers.get_mut(&id).and_then(next) {
            match step {
                UndoStep::Undo => self.undo_active()?,
                UndoStep::Redo => self.redo_active()?,
            };
        }
        Ok(())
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

        let new_id = self.insert_buffer(buf);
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
            win.cursor = CharIdx(win.cursor.0.min(buf.text_end().0));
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

    /// Shows `edits` of `buffer_id` in its windows, with the cursors that were
    /// at `places` still on their text.
    fn sync_windows_with(&mut self, buffer_id: BufferId, edits: &[InputEdit], places: &[Place]) {
        self.follow_text(places, edits);
        self.follow_places(buffer_id, edits);
        self.sync_windows_for_buffer(buffer_id, BufferEdits::Incremental(edits));
        self.keep_heights(places);
    }

    pub(super) fn sync_windows_for_buffer(&mut self, buffer_id: BufferId, edits: BufferEdits<'_>) {
        let Some(buf) = self.buffers.get(&buffer_id) else {
            return;
        };
        let max_char = buf.text_end().0;
        let line_count = buf.len_lines();
        for win in self.windows.values_mut() {
            if win.buffer_id == buffer_id {
                win.cursor = CharIdx(win.cursor.0.min(max_char));
                if !win.closed_folds.is_empty() {
                    let followed =
                        win.held_layout.is_some() || win.folds_buffer_version == win.cached_version;
                    let changed = if followed {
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

#[cfg(all(test, unix))]
#[path = "same_file_tests.rs"]
mod same_file_tests;
