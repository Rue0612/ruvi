//! Windows and tabs: splitting, closing, focusing, resizing and scrolling
//! them, including `scrollbind`.

use super::*;

impl EditorState {
    /// Splits the active window along `axis`, cloning buffer/cursor/options into the new window
    /// and focusing the new window.
    pub fn split_active(&mut self, axis: SplitAxis, place_second: bool) -> WindowId {
        let new_id = self.clone_active_window();
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        let _ = tab
            .root
            .split_window(self.active_window, new_id, axis, place_second);
        tab.active_window = new_id;
        self.set_active_window(new_id);
        self.sync_tabs_cache_for(self.active_tab);
        self.refresh_diff_cache();
        new_id
    }

    /// Opens a new window of `kind` showing the active buffer and focuses it.
    ///
    /// Where it goes follows [`WindowPlacement`]: a new tabpage after the
    /// current one (`:tab split`), or a split along `axis` like
    /// [`Self::split_active`].
    pub fn open_window(
        &mut self,
        kind: WindowKind,
        axis: SplitAxis,
        place_second: bool,
    ) -> WindowId {
        match self.window_placement.mode_for(kind) {
            WindowOpen::Split => self.split_active(axis, place_second),
            WindowOpen::Tab => self.tab_split_active(),
        }
    }

    /// Opens the active buffer in a new window in a new tabpage after the
    /// current one and focuses it (`:tab split`).
    pub fn tab_split_active(&mut self) -> WindowId {
        let win_id = self.clone_active_window();
        self.insert_tab_after_active(win_id);
        win_id
    }

    /// Creates a window that copies the active one (buffer, cursor, scroll,
    /// options, jump list) without placing it in any tabpage.
    pub(super) fn clone_active_window(&mut self) -> WindowId {
        let new_id = WindowId(self.next_window_id);
        self.next_window_id = self.next_window_id.saturating_add(1);

        let cur = &self.windows[&self.active_window];
        let mut new_win =
            WindowState::new(new_id, cur.buffer_id, cur.options.clone(), cur.viewport);
        new_win.gutter_hidden = cur.gutter_hidden;
        new_win.alternate_buffer = cur.alternate_buffer;
        new_win.cursor = cur.cursor;
        new_win.top_visual_row = cur.top_visual_row;
        new_win.left_col = cur.left_col;
        new_win.jumplist = cur.jumplist.clone();
        if let Some(buf) = self.buffers.get(&new_win.buffer_id) {
            rebuild_window_display_map(&mut new_win, buf);
        }
        self.windows.insert(new_id, new_win);
        new_id
    }

    /// Puts `win_id` alone in a new tabpage right after the active one and
    /// focuses it.
    pub(super) fn insert_tab_after_active(&mut self, win_id: WindowId) -> TabId {
        let tab_id = TabId(self.next_tab_id);
        self.next_tab_id = self.next_tab_id.saturating_add(1);
        self.tab_pages.insert(tab_id, TabPage::new(tab_id, win_id));
        if let Some(pos) = self.tab_order.iter().position(|&id| id == self.active_tab) {
            self.tab_order.insert(pos + 1, tab_id);
        } else {
            self.tab_order.push(tab_id);
        }
        self.tabs.insert(tab_id, vec![win_id]);

        self.active_tab = tab_id;
        self.set_active_window(win_id);
        self.refresh_diff_cache();
        tab_id
    }

    /// Closes the active window (or active tab if it has 1 window and other tabs remain).
    ///
    /// Returns `Err(LayoutError::CannotCloseLastWindow)` when closing the last window of the
    /// last tabpage (`E444`).
    pub fn close_active_window(&mut self) -> Result<WindowId, LayoutError> {
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        match tab.root.close_window(self.active_window) {
            Ok(next_focus) => {
                let closed_id = self.active_window;
                tab.active_window = next_focus;
                self.set_active_window(next_focus);
                self.windows.remove(&closed_id);
                self.sync_tabs_cache_for(self.active_tab);
                self.refresh_diff_cache();
                Ok(next_focus)
            }
            Err(LayoutError::CannotCloseLastWindow) => {
                if self.tab_order.len() > 1 {
                    let _ = self.close_tab()?;
                    Ok(self.active_window)
                } else {
                    Err(LayoutError::CannotCloseLastWindow)
                }
            }
            Err(err) => Err(err),
        }
    }

    /// Closes all other windows in the active tabpage (`<C-w>o` / `:only`), returning closed IDs.
    pub fn only_active_window(&mut self) -> Vec<WindowId> {
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        let closed = tab.root.only_window(self.active_window);
        for wid in &closed {
            self.windows.remove(wid);
        }
        self.sync_tabs_cache_for(self.active_tab);
        self.refresh_diff_cache();
        closed
    }

    /// Moves focus to the nearest neighbor window in `dir` within `area`.
    pub fn focus_window_direction(&mut self, dir: NavDirection, area: Rect) -> Option<WindowId> {
        let tab = &self.tab_pages[&self.active_tab];
        let target = tab.root.navigate(self.active_window, dir, area)?;
        self.focus_window(target);
        Some(target)
    }

    /// Cycles focus across windows in the active tabpage (`<C-w>w` / `<C-w>W`).
    pub fn focus_window_cycle(&mut self, forward: bool) -> Option<WindowId> {
        let tab = &self.tab_pages[&self.active_tab];
        let target = tab.root.cycle_window(self.active_window, forward)?;
        self.focus_window(target);
        Some(target)
    }

    /// Focuses `id` (switching tabpages if `id` belongs to another tab).
    pub fn focus_window(&mut self, id: WindowId) -> bool {
        if !self.windows.contains_key(&id) {
            return false;
        }
        if let Some((&tab_id, _)) = self
            .tab_pages
            .iter()
            .find(|(_, tp)| tp.root.contains_window(id))
        {
            self.active_tab = tab_id;
            if let Some(tp) = self.tab_pages.get_mut(&tab_id) {
                tp.active_window = id;
            }
            self.set_active_window(id);
            self.refresh_diff_cache();
            true
        } else {
            false
        }
    }

    /// Makes `id` the active window and records it in the focus history.
    pub(super) fn set_active_window(&mut self, id: WindowId) {
        self.active_window = id;
        let windows = &self.windows;
        self.window_mru.record(id, |w| windows.contains_key(&w));
    }

    /// Windows from most to least recently focused, across all tabpages.
    #[must_use]
    pub fn recent_windows(&self) -> &[WindowId] {
        self.window_mru.order()
    }

    /// Focuses the previously used window in any tabpage, like Alt+Tab
    /// (`window.switch_recent`, `<S-Tab>`). Presses within
    /// [`crate::window_mru::SWITCH_CHAIN_TIMEOUT`] of each other go further
    /// back; `now` is the time of the press. Returns the focused window, or
    /// `None` when no other window is open.
    pub fn switch_recent_window(&mut self, now: std::time::Instant) -> Option<WindowId> {
        let tab_pages = &self.tab_pages;
        let target = self
            .window_mru
            .switch_target(self.active_window, now, |w| {
                tab_pages.values().any(|tp| tp.root.contains_window(w))
            })?;
        self.focus_window(target).then_some(target)
    }

    /// Resizes the nearest ancestor split along `axis` containing the active window.
    pub fn resize_active_window(&mut self, axis: SplitAxis, delta_permille: i16) -> bool {
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        tab.root
            .resize_split(self.active_window, axis, delta_permille)
    }

    /// Equalizes all split ratios in the active tabpage (`<C-w>=`).
    pub fn equalize_windows(&mut self) {
        let tab = self
            .tab_pages
            .get_mut(&self.active_tab)
            .expect("active tab must exist");
        tab.root.equalize();
    }

    /// Opens a new tabpage containing a fresh empty buffer and focuses it.
    pub fn new_tab(&mut self) -> TabId {
        let buf_id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        self.buffers.insert(buf_id, Buffer::new());

        let win_id = WindowId(self.next_window_id);
        self.next_window_id = self.next_window_id.saturating_add(1);
        let mut win = WindowState::new(win_id, buf_id, self.default_options.clone(), (80, 24));
        rebuild_window_display_map(&mut win, &self.buffers[&buf_id]);
        self.windows.insert(win_id, win);
        self.insert_tab_after_active(win_id)
    }

    /// Closes the active tabpage and switches to an adjacent tabpage.
    ///
    /// Returns `Err(LayoutError::CannotCloseLastWindow)` if only one tabpage remains.
    pub fn close_tab(&mut self) -> Result<TabId, LayoutError> {
        if self.tab_order.len() <= 1 {
            return Err(LayoutError::CannotCloseLastWindow);
        }
        let pos = self
            .tab_order
            .iter()
            .position(|&id| id == self.active_tab)
            .unwrap_or(0);
        let old_tab_id = self.tab_order.remove(pos);
        self.tabs.remove(&old_tab_id);
        if let Some(old_tab) = self.tab_pages.remove(&old_tab_id) {
            for wid in old_tab.root.window_ids() {
                self.windows.remove(&wid);
            }
        }
        let new_pos = pos.min(self.tab_order.len() - 1);
        let next_tab_id = self.tab_order[new_pos];
        self.active_tab = next_tab_id;
        self.set_active_window(self.tab_pages[&next_tab_id].active_window);
        self.refresh_diff_cache();
        Ok(next_tab_id)
    }

    /// Switches to the next tabpage (`gt`), wrapping around.
    pub fn next_tab(&mut self) -> TabId {
        if self.tab_order.is_empty() {
            return self.active_tab;
        }
        let pos = self
            .tab_order
            .iter()
            .position(|&id| id == self.active_tab)
            .unwrap_or(0);
        let next_id = self.tab_order[(pos + 1) % self.tab_order.len()];
        let _ = self.switch_tab(next_id);
        next_id
    }

    /// Switches to the previous tabpage (`gT`), wrapping around.
    pub fn prev_tab(&mut self) -> TabId {
        if self.tab_order.is_empty() {
            return self.active_tab;
        }
        let pos = self
            .tab_order
            .iter()
            .position(|&id| id == self.active_tab)
            .unwrap_or(0);
        let prev_id = self.tab_order[(pos + self.tab_order.len() - 1) % self.tab_order.len()];
        let _ = self.switch_tab(prev_id);
        prev_id
    }

    /// Switches focus to `id` if that tabpage exists.
    pub fn switch_tab(&mut self, id: TabId) -> bool {
        let Some(tp) = self.tab_pages.get(&id) else {
            return false;
        };
        let win_id = tp.active_window;
        self.active_tab = id;
        self.set_active_window(win_id);
        self.refresh_diff_cache();
        true
    }

    /// Returns the number of open tabpages.
    #[must_use]
    pub fn tab_count(&self) -> usize {
        self.tab_order.len()
    }

    /// Returns the number of windows in the active tabpage.
    #[must_use]
    pub fn active_tab_window_count(&self) -> usize {
        self.tab_pages[&self.active_tab].root.window_ids().len()
    }

    /// The tabpage that holds window `id`.
    #[must_use]
    pub fn tab_of_window(&self, id: WindowId) -> Option<TabId> {
        self.tab_pages
            .iter()
            .find(|(_, tp)| tp.root.contains_window(id))
            .map(|(&tab_id, _)| tab_id)
    }

    /// Enables or disables `scrollbind` on `win_id`.
    pub fn set_window_scrollbind(&mut self, win_id: WindowId, enabled: bool) {
        if let Some(win) = self.windows.get_mut(&win_id) {
            win.scrollbind = enabled;
        }
    }

    /// Scrolls the active window vertically by `delta` visual rows and propagates
    /// to sibling `scrollbind` windows.
    pub fn scroll_active_vertical(&mut self, delta: isize) -> VisualRow {
        let win = self
            .windows
            .get_mut(&self.active_window)
            .expect("active window must exist");
        let old_top = win.top_visual_row;
        let max_top = win.display_map.visual_line_count().saturating_sub(1);
        let next_top = (old_top.0.cast_signed() + delta)
            .clamp(0, max_top.cast_signed())
            .cast_unsigned();
        win.top_visual_row = VisualRow(next_top);
        self.sync_scrollbind_from_active(old_top);
        VisualRow(next_top)
    }

    /// Sets the active window's `top_visual_row` (clamped) and propagates `scrollbind`.
    pub fn set_active_top_visual_row(&mut self, top: VisualRow) -> VisualRow {
        let win = self
            .windows
            .get_mut(&self.active_window)
            .expect("active window must exist");
        let old_top = win.top_visual_row;
        let max_top = win.display_map.visual_line_count().saturating_sub(1);
        let clamped = VisualRow(top.0.min(max_top));
        win.top_visual_row = clamped;
        self.sync_scrollbind_from_active(old_top);
        clamped
    }

    /// Scrolls `win_id` vertically by `delta` visual rows and propagates `scrollbind` if enabled.
    pub fn scroll_window_vertical(&mut self, win_id: WindowId, delta: isize) -> Option<VisualRow> {
        let win = self.windows.get_mut(&win_id)?;
        let old_top = win.top_visual_row;
        let max_top = win.display_map.visual_line_count().saturating_sub(1);
        let next_top = (old_top.0.cast_signed() + delta)
            .clamp(0, max_top.cast_signed())
            .cast_unsigned();
        win.top_visual_row = VisualRow(next_top);
        self.sync_scrollbind_from_window(win_id, old_top);
        Some(VisualRow(next_top))
    }

    pub(super) fn sync_scrollbind_from_active(&mut self, old_top: VisualRow) {
        self.sync_scrollbind_from_window(self.active_window, old_top);
    }

    pub(super) fn sync_scrollbind_from_window(&mut self, source_id: WindowId, old_top: VisualRow) {
        let Some(source_win) = self.windows.get(&source_id) else {
            return;
        };
        if !source_win.scrollbind {
            return;
        }
        let new_top = source_win.top_visual_row;
        if new_top == old_top {
            return;
        }
        let delta = new_top.0.cast_signed() - old_top.0.cast_signed();
        let source_diff_mode = source_win.diff_mode;
        let source_buf_id = source_win.buffer_id;
        let source_dm = Arc::clone(&source_win.display_map);

        let sibling_ids: Vec<WindowId> = self.tab_pages[&self.active_tab]
            .root
            .window_ids()
            .into_iter()
            .filter(|&wid| wid != source_id && self.windows.get(&wid).is_some_and(|w| w.scrollbind))
            .collect();
        if sibling_ids.is_empty() {
            return;
        }

        if source_diff_mode {
            self.refresh_diff_cache();
        }

        let diff_cache = self.diff_cache.clone();

        let Some(source_buf) = self.buffers.get(&source_buf_id) else {
            return;
        };
        let source_rope = source_buf.rope().clone();
        let source_bp = source_dm.visual_to_buffer(new_top, DisplayCol(0), &source_rope);
        let source_row_start_vrow = source_dm
            .buffer_to_visual(source_bp.row, 0, &source_rope)
            .row
            .0;
        let sub_wrap = new_top.0.saturating_sub(source_row_start_vrow);

        for sib_id in sibling_ids {
            let Some(sib_buf_id) = self.windows.get(&sib_id).map(|w| w.buffer_id) else {
                continue;
            };
            let Some(sib_buf) = self.buffers.get(&sib_buf_id) else {
                continue;
            };

            let target_top = if source_diff_mode
                && self.windows[&sib_id].diff_mode
                && let Some(ref dc) = diff_cache
                && ((source_id == dc.left_win && sib_id == dc.right_win)
                    || (source_id == dc.right_win && sib_id == dc.left_win))
            {
                let source_is_left = source_id == dc.left_win;
                let sib_row = map_diff_row(&dc.aligned_rows, source_bp.row, source_is_left)
                    .unwrap_or(source_bp.row)
                    .min(BufferRow(sib_buf.len_lines().saturating_sub(1)));
                let sib_win = self.windows.get_mut(&sib_id).unwrap();
                rebuild_window_display_map(sib_win, sib_buf);
                let sib_vrow = sib_win
                    .display_map
                    .buffer_to_visual(sib_row, 0, sib_buf.rope())
                    .row
                    .0
                    + sub_wrap;
                let max_vrow = sib_win.display_map.visual_line_count().saturating_sub(1);
                VisualRow(sib_vrow.min(max_vrow))
            } else {
                let sib_win = self.windows.get_mut(&sib_id).unwrap();
                rebuild_window_display_map(sib_win, sib_buf);
                let max_vrow = sib_win.display_map.visual_line_count().saturating_sub(1);
                let shifted = (sib_win.top_visual_row.0.cast_signed() + delta)
                    .clamp(0, max_vrow.cast_signed())
                    .cast_unsigned();
                VisualRow(shifted)
            };

            if let Some(sib_win) = self.windows.get_mut(&sib_id) {
                sib_win.top_visual_row = target_top;
            }
        }
    }
}

impl EditorState {
    /// Replaces the default [`WindowOptions`] and those of every open window
    /// with `new`, and refreshes their display maps.
    ///
    /// A window's `tabstop` may come from its file's `.editorconfig`, so it is
    /// kept unless the config's own `tabstop` changed (`old_tabstop != new.tabstop`).
    pub fn apply_options_to_all_windows(&mut self, old_tabstop: u8, new: &WindowOptions) {
        let keep_tabstop = old_tabstop == new.tabstop;
        self.default_options = new.clone();
        let active = self.active_window;
        let active_top = self.windows.get(&active).map(|win| win.top_visual_row);
        for win in self.windows.values_mut() {
            let mut options = new.clone();
            if keep_tabstop {
                options.tabstop = win.options.tabstop;
            }
            win.options = options;
            if win.gutter_hidden {
                win.hide_gutter();
            }
            if let Some(buf) = self.buffers.get(&win.buffer_id) {
                rebuild_window_display_map(win, buf);
                ensure_cursor_visible_in_window(win, buf);
            }
        }
        if let Some(old_top) = active_top {
            self.sync_scrollbind_from_active(old_top);
        }
    }
}
