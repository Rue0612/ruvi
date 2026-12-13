//! The quickfix and location lists and their windows.

use super::*;

impl EditorState {
    /// Returns a shared reference to the global [`QuickfixList`].
    #[must_use]
    pub const fn quickfix(&self) -> &QuickfixList {
        &self.quickfix
    }

    /// Returns a mutable reference to the global [`QuickfixList`].
    pub const fn quickfix_mut(&mut self) -> &mut QuickfixList {
        &mut self.quickfix
    }

    /// Returns a shared reference to the active window's location list.
    #[must_use]
    pub fn active_loclist(&self) -> &QuickfixList {
        &self.windows[&self.active_window].loclist
    }

    /// Returns a mutable reference to the active window's location list.
    pub fn active_loclist_mut(&mut self) -> &mut QuickfixList {
        &mut self
            .windows
            .get_mut(&self.active_window)
            .expect("active window must exist")
            .loclist
    }

    /// Opens or refreshes a bottom horizontal quickfix/location-list split (`:copen` / `:lopen`).
    pub fn open_quickfix_window(&mut self, kind: QfWindowKind) -> WindowId {
        let origin_win = match kind {
            QfWindowKind::Quickfix => self.active_window,
            QfWindowKind::Location(w) if self.windows.contains_key(&w) => w,
            QfWindowKind::Location(_) => self.active_window,
        };
        let entries: Vec<QuickfixEntry> = match kind {
            QfWindowKind::Quickfix => self.quickfix.entries().to_vec(),
            QfWindowKind::Location(_) => self
                .windows
                .get(&origin_win)
                .map_or_else(Vec::new, |w| w.loclist.entries().to_vec()),
        };

        let qf_buf = format_quickfix_buffer(&entries);
        let qf_buf_id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        self.buffers.insert(qf_buf_id, qf_buf);

        if let Some(qf_win_id) = self.find_quickfix_window(kind) {
            let old_buf_id = self.windows[&qf_win_id].buffer_id;
            let preserved_origin = if origin_win == qf_win_id {
                self.windows[&qf_win_id].qf_origin_window
            } else {
                Some(origin_win)
            };
            self.focus_window(qf_win_id);
            if let Some(win) = self.windows.get_mut(&qf_win_id) {
                win.buffer_id = qf_buf_id;
                win.cursor = CharIdx(0);
                win.top_visual_row = VisualRow(0);
                win.left_col = DisplayCol(0);
                win.qf_origin_window = preserved_origin;
                rebuild_window_display_map(win, &self.buffers[&qf_buf_id]);
            }
            if !self.windows.values().any(|w| w.buffer_id == old_buf_id) {
                self.buffers.remove(&old_buf_id);
            }
            return qf_win_id;
        }

        let qf_win_id = self.open_window(WindowKind::List, SplitAxis::Horizontal, true);
        if let Some(win) = self.windows.get_mut(&qf_win_id) {
            win.buffer_id = qf_buf_id;
            win.alternate_buffer = None;
            win.cursor = CharIdx(0);
            win.top_visual_row = VisualRow(0);
            win.left_col = DisplayCol(0);
            win.qf_kind = Some(kind);
            win.qf_origin_window = Some(origin_win);
            rebuild_window_display_map(win, &self.buffers[&qf_buf_id]);
        }
        qf_win_id
    }

    /// The open quickfix or location-list window of `kind`: in the active tab
    /// when lists open as splits (Vim), in any tab when they open in tabs.
    pub(super) fn find_quickfix_window(&self, kind: QfWindowKind) -> Option<WindowId> {
        let is_match = |wid: &WindowId| self.windows.get(wid).and_then(|w| w.qf_kind) == Some(kind);
        match self.window_placement.mode_for(WindowKind::List) {
            WindowOpen::Split => self.tab_pages[&self.active_tab]
                .root
                .window_ids()
                .into_iter()
                .find(is_match),
            WindowOpen::Tab => self.windows.keys().copied().find(is_match),
        }
    }

    /// Closes the open quickfix or location-list window (`:cclose` /
    /// `:lclose`): the one in the active tab when lists open as splits, in any
    /// tab when they open in tabs. Focus goes back to the window the list was
    /// opened from when it still exists.
    pub fn close_quickfix_window(&mut self, kind: QfWindowKind) -> bool {
        let Some(qf_win_id) = self.find_quickfix_window(kind) else {
            return false;
        };
        let origin = self.windows[&qf_win_id].qf_origin_window;
        let qf_buf_id = self.windows[&qf_win_id].buffer_id;
        let Some(tab_id) = self.tab_of_window(qf_win_id) else {
            return false;
        };
        let alone_in_tab = self.tab_pages[&tab_id].root.window_ids().len() == 1;
        if alone_in_tab {
            if self.tab_order.len() <= 1 {
                return false;
            }
            self.switch_tab(tab_id);
            if self.close_tab().is_err() {
                return false;
            }
            if let Some(origin) = origin.filter(|&id| id != qf_win_id) {
                self.focus_window(origin);
            }
        } else {
            let tab = self
                .tab_pages
                .get_mut(&tab_id)
                .expect("tab of window exists");
            let Ok(fallback) = tab.root.close_window(qf_win_id) else {
                return false;
            };
            let next_focus = origin
                .filter(|&id| id != qf_win_id && tab.root.contains_window(id))
                .unwrap_or(fallback);
            tab.active_window = next_focus;
            self.windows.remove(&qf_win_id);
            self.sync_tabs_cache_for(tab_id);
            if tab_id == self.active_tab {
                self.set_active_window(next_focus);
            }
        }
        if !self.windows.values().any(|w| w.buffer_id == qf_buf_id) {
            self.buffers.remove(&qf_buf_id);
        }
        self.refresh_diff_cache();
        true
    }

    /// Jumps to `entry` in the active window, recording the origin in the jump list.
    pub fn jump_to_quickfix_entry(&mut self, entry: &QuickfixEntry) -> Result<(), IoError> {
        self.record_jump();
        if let Some(bid) = entry.buffer_id
            && self.buffers.contains_key(&bid)
        {
            if bid != self.active_buffer_id() {
                self.focus_buffer_in_active_window(bid);
            }
        } else if !entry.path.as_os_str().is_empty() {
            let _ = self.open_file(&entry.path)?;
        }
        let target_pt = BufferPoint::new(entry.row, entry.col);
        let char_pos = self.active_buffer().point_to_char(target_pt);
        self.set_cursor(char_pos);
        Ok(())
    }
}

pub(super) fn format_quickfix_buffer(entries: &[QuickfixEntry]) -> Buffer {
    let mut text = String::new();
    for (idx, e) in entries.iter().enumerate() {
        if idx > 0 {
            text.push('\n');
        }
        let path = if e.path.as_os_str().is_empty() {
            "[No Name]".to_owned()
        } else {
            e.path.display().to_string()
        };
        let _ = write!(text, "{path}:{}:{}: {}", e.row.0 + 1, e.col + 1, e.text);
    }
    let mut buf = Buffer::from_text(&text);
    buf.set_readonly(true);
    buf.set_filetype(Some(CompactString::const_new("qf")));
    buf.mark_saved();
    buf
}
