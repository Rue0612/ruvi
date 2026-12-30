//! Marks and the jump list (`<C-o>`, `<C-i>`).

use super::*;
use crate::path_util::shown_from_cwd;

impl GlobalMark {
    /// Where the mark is, for the user: `src/main.rs:12`.
    #[must_use]
    pub fn place(&self) -> String {
        let line = self.row.0 + 1;
        match &self.path {
            Some(path) => format!("{}:{line}", shown_from_cwd(path).display()),
            None => format!("line {line}"),
        }
    }
}

impl EditorState {
    /// Sets a local (`'a'..='z'`, special) or global (`'A'..='Z'`, `'0'..='9'`) mark at the
    /// active cursor position.
    pub fn set_mark(&mut self, name: char) -> bool {
        let (row, byte_col) = self.cursor_row_byte_col();
        let bid = self.active_buffer_id();
        if name.is_ascii_uppercase() || name.is_ascii_digit() {
            let path = self.buffers[&bid].path().cloned();
            self.global_marks.insert(
                name,
                GlobalMark {
                    buffer_id: Some(bid),
                    path,
                    row,
                    byte_col,
                },
            );
            true
        } else {
            self.buffers
                .get_mut(&bid)
                .is_some_and(|buf| buf.set_mark(name, BufferPoint::new(row, byte_col)))
        }
    }

    /// Returns a global mark by name (`'A'..='Z'` or `'0'..='9'`), if set.
    #[must_use]
    pub fn global_mark(&self, name: char) -> Option<&GlobalMark> {
        self.global_marks.get(&name)
    }

    /// Iterates over all recorded global marks in name order.
    pub fn iter_global_marks(&self) -> impl Iterator<Item = (char, &GlobalMark)> {
        self.global_marks.iter().map(|(&name, mark)| (name, mark))
    }

    /// Inserts or updates a global mark directly (e.g. when restoring persisted state).
    pub fn set_global_mark(&mut self, name: char, mark: GlobalMark) {
        self.global_marks.insert(name, mark);
    }

    /// Jumps to a local, special, or global mark, switching or reopening files as needed.
    pub fn jump_to_mark(&mut self, name: char) -> Result<Option<BufferPoint>, IoError> {
        if name.is_ascii_uppercase() || name.is_ascii_digit() {
            let Some(gm) = self.global_marks.get(&name).cloned() else {
                return Ok(None);
            };
            self.record_jump();
            if let Some(bid) = gm.buffer_id
                && self.buffers.contains_key(&bid)
            {
                self.go_to_buffer(bid);
            } else if let Some(ref path) = gm.path {
                let opened_id = self.open_file(path)?;
                if let Some(stored) = self.global_marks.get_mut(&name) {
                    stored.buffer_id = Some(opened_id);
                }
            } else {
                return Ok(None);
            }
            let target_pt = BufferPoint::new(gm.row, gm.byte_col);
            let char_pos = self.active_buffer().point_to_char(target_pt);
            self.set_cursor(char_pos);
            let (actual_row, actual_col) = self.cursor_row_byte_col();
            return Ok(Some(BufferPoint::new(actual_row, actual_col)));
        }

        let bid = self.active_buffer_id();
        let Some(target_pt) = self.buffers[&bid].mark(name) else {
            return Ok(None);
        };
        self.record_jump();
        let char_pos = self.buffers[&bid].point_to_char(target_pt);
        self.set_cursor(char_pos);
        Ok(Some(target_pt))
    }

    /// Records the active window's current position in its [`JumpList`] and updates
    /// the `'\''` and `` '`' `` marks on the active buffer.
    pub fn record_jump(&mut self) {
        let win_id = self.active_window;
        let (row, byte_col) = self.cursor_row_byte_col();
        let bid = self.windows[&win_id].buffer_id;
        let path = self.buffers[&bid].path().cloned();
        if let Some(win) = self.windows.get_mut(&win_id) {
            win.jumplist.push(JumpEntry {
                buffer_id: bid,
                path,
                row,
                byte_col,
            });
        }
        if let Some(buf) = self.buffers.get_mut(&bid) {
            let pt = BufferPoint::new(row, byte_col);
            buf.set_mark('\'', pt);
            buf.set_mark('`', pt);
        }
    }

    /// Steps backward in the active window's [`JumpList`] (`<C-o>`).
    pub fn jump_back(&mut self) -> Result<bool, IoError> {
        let win_id = self.active_window;
        let (row, byte_col) = self.cursor_row_byte_col();
        let bid = self.windows[&win_id].buffer_id;
        let path = self.buffers[&bid].path().cloned();
        let current = JumpEntry {
            buffer_id: bid,
            path,
            row,
            byte_col,
        };
        let buffers = &self.buffers;
        let target = self.windows.get_mut(&win_id).and_then(|w| {
            let mut target = w.jumplist.jump_back(current)?;
            while !can_reach(buffers, &target) {
                target = w.jumplist.jump_back(target)?;
            }
            Some(target)
        });
        let Some(target) = target else {
            return Ok(false);
        };
        self.apply_jump_target(&target)?;
        Ok(true)
    }

    /// Steps forward in the active window's [`JumpList`] (`<C-i>`).
    pub fn jump_forward(&mut self) -> Result<bool, IoError> {
        let buffers = &self.buffers;
        let target = self.windows.get_mut(&self.active_window).and_then(|w| {
            std::iter::from_fn(|| w.jumplist.jump_forward())
                .find(|target| can_reach(buffers, target))
        });
        let Some(target) = target else {
            return Ok(false);
        };
        self.apply_jump_target(&target)?;
        Ok(true)
    }

    pub(super) fn apply_jump_target(&mut self, target: &JumpEntry) -> Result<(), IoError> {
        if self.buffers.contains_key(&target.buffer_id) {
            self.go_to_buffer(target.buffer_id);
        } else if let Some(ref path) = target.path {
            let _ = self.open_file(path)?;
        }
        let target_pt = BufferPoint::new(target.row, target.byte_col);
        let char_pos = self.active_buffer().point_to_char(target_pt);
        self.set_cursor(char_pos);
        Ok(())
    }
}

/// Whether the place `jump` points at still exists: a buffer without a file
/// (a help page) is gone once closed.
fn can_reach(buffers: &BTreeMap<BufferId, Buffer>, jump: &JumpEntry) -> bool {
    jump.path.is_some() || buffers.contains_key(&jump.buffer_id)
}
