//! Diff mode between two windows: pairing them, the cached alignment, filler
//! rows and hunk jumps.

use std::borrow::Cow;

use super::*;
use crate::file_lines::line_count;

impl EditorState {
    /// Enables `diff_mode` and `scrollbind` on `left` and `right` windows and refreshes diff cache.
    pub fn enable_diff_pair(&mut self, left: WindowId, right: WindowId) {
        if let Some(w) = self.windows.get_mut(&left) {
            w.diff_mode = true;
            w.scrollbind = true;
        }
        if let Some(w) = self.windows.get_mut(&right) {
            w.diff_mode = true;
            w.scrollbind = true;
        }
        self.refresh_diff_cache();
    }

    /// Enables or disables `diff_mode` (and `scrollbind`) on the active window (`:diffthis` / `:diffoff`).
    pub fn set_active_diff(&mut self, enabled: bool) {
        if let Some(win) = self.windows.get_mut(&self.active_window) {
            win.diff_mode = enabled;
            win.scrollbind = enabled;
        }
        self.refresh_diff_cache();
    }

    /// Disables `diff_mode` and `scrollbind` across all windows in the active tab (`:diffoff!`).
    pub fn diffoff_tab(&mut self) {
        let wids = self.tab_pages[&self.active_tab].root.window_ids();
        for wid in wids {
            if let Some(win) = self.windows.get_mut(&wid) {
                win.diff_mode = false;
                win.scrollbind = false;
            }
        }
        *self.diff_cache.borrow_mut() = None;
        self.diff_dirty.set(false);
    }

    /// Jumps `count` diff hunks forward (`]c`) or backward (`[c`) in the active diff window.
    pub fn jump_diff_hunk(&mut self, forward: bool, count: usize) -> bool {
        let Some(cache) = self.active_diff_cache() else {
            return false;
        };
        let is_old = if self.active_window == cache.left_win {
            true
        } else if self.active_window == cache.right_win {
            false
        } else {
            return false;
        };
        let hunks = &cache.hunks;
        if hunks.is_empty() {
            return false;
        }

        let (cur_row, _) = self.cursor_row_byte_col();
        let mut row = cur_row.0;
        let mut target_row = None;
        for _ in 0..count.max(1) {
            let found = if forward {
                next_hunk_for_side(hunks, row, is_old)
            } else {
                prev_hunk_for_side(hunks, row, is_old)
            };
            let Some(h) = found else {
                break;
            };
            let next_row = if is_old { h.old_start } else { h.new_start };
            row = next_row;
            target_row = Some(next_row);
        }

        let Some(dest_row) = target_row else {
            return false;
        };
        let rope = self.active_buffer().rope();
        let clamped_row = dest_row.min(line_count(rope).saturating_sub(1));
        let char_idx = CharIdx(rope.line_to_char(clamped_row));
        self.set_cursor(char_idx);
        true
    }

    /// Returns the diff virtual filler-row counts before each buffer row for `window_id`,
    /// if `window_id` is part of the active tab's diff pair.
    #[must_use]
    pub fn window_diff_filler_before(
        &self,
        window_id: WindowId,
    ) -> Option<Arc<BTreeMap<BufferRow, u16>>> {
        let dc = self.active_diff_cache()?;
        if window_id == dc.left_win {
            Some(Arc::clone(&dc.left_filler_before))
        } else if window_id == dc.right_win {
            Some(Arc::clone(&dc.right_filler_before))
        } else {
            None
        }
    }

    pub(super) fn active_diff_cache(&self) -> Option<Arc<DiffPairCache>> {
        let Some((lw, rw)) = self.active_diff_pair_ids() else {
            *self.diff_cache.borrow_mut() = None;
            self.diff_dirty.set(false);
            return None;
        };
        let lb = self.windows.get(&lw)?.buffer_id;
        let rb = self.windows.get(&rw)?.buffer_id;
        let lv = self.buffers.get(&lb)?.version();
        let rv = self.buffers.get(&rb)?.version();
        if !self.diff_dirty.get() {
            let cached = self.diff_cache.borrow();
            if let Some(ref c) = *cached
                && c.left_win == lw
                && c.left_buf == lb
                && c.left_ver == lv
                && c.right_win == rw
                && c.right_buf == rb
                && c.right_ver == rv
            {
                return Some(Arc::clone(c));
            }
        }
        let computed = self.compute_diff_pair(lw, rw);
        self.diff_cache.borrow_mut().clone_from(&computed);
        self.diff_dirty.set(false);
        computed
    }

    pub(super) fn invalidate_diff_cache_for_buffer(&mut self, buffer_id: BufferId) {
        let in_cached_pair = self
            .diff_cache
            .borrow()
            .as_ref()
            .is_some_and(|c| c.left_buf == buffer_id || c.right_buf == buffer_id);
        let in_active_pair = self.active_diff_pair_ids().is_some_and(|(lw, rw)| {
            self.windows
                .get(&lw)
                .is_some_and(|w| w.buffer_id == buffer_id)
                || self
                    .windows
                    .get(&rw)
                    .is_some_and(|w| w.buffer_id == buffer_id)
        });
        if in_cached_pair || in_active_pair {
            self.diff_dirty.set(true);
        }
    }

    pub(super) fn active_diff_pair_ids(&self) -> Option<(WindowId, WindowId)> {
        let tab = self.tab_pages.get(&self.active_tab)?;
        let diff_wins: Vec<WindowId> = tab
            .root
            .window_ids()
            .into_iter()
            .filter(|wid| self.windows.get(wid).is_some_and(|w| w.diff_mode))
            .collect();
        if diff_wins.len() <= 1 {
            return None;
        }
        if diff_wins.len() == 2 {
            return Some((diff_wins[0], diff_wins[1]));
        }
        if let Some(active_pos) = diff_wins.iter().position(|&id| id == self.active_window) {
            let other_pos = usize::from(active_pos == 0);
            if active_pos < other_pos {
                Some((diff_wins[active_pos], diff_wins[other_pos]))
            } else {
                Some((diff_wins[other_pos], diff_wins[active_pos]))
            }
        } else {
            Some((diff_wins[0], diff_wins[1]))
        }
    }

    pub(super) fn refresh_diff_cache(&mut self) {
        let _ = self.active_diff_cache();
    }

    pub(super) fn window_diff_inline(
        &self,
        dc: &DiffPairCache,
        is_left: bool,
        win: &WindowState,
        height: u16,
    ) -> BTreeMap<BufferRow, Vec<(usize, usize)>> {
        let (Some(lb), Some(rb)) = (
            self.buffers.get(&dc.left_buf),
            self.buffers.get(&dc.right_buf),
        ) else {
            return BTreeMap::new();
        };
        let rows = visible_buffer_rows(win, height);
        let start_idx = dc.modified_pairs.partition_point(|&(lr, rr)| {
            let side_row = if is_left { lr.0 } else { rr.0 };
            side_row < rows.start
        });
        let mut inline = BTreeMap::new();
        for &(lr, rr) in &dc.modified_pairs[start_idx..] {
            let side_row = if is_left { lr } else { rr };
            if side_row.0 >= rows.end {
                break;
            }
            let old_line: Cow<'_, str> = lb.line(lr).map_or(Cow::Borrowed(""), |s| {
                s.as_str()
                    .map_or_else(|| Cow::Owned(s.to_string()), Cow::Borrowed)
            });
            let new_line: Cow<'_, str> = rb.line(rr).map_or(Cow::Borrowed(""), |s| {
                s.as_str()
                    .map_or_else(|| Cow::Owned(s.to_string()), Cow::Borrowed)
            });
            let (old_ranges, new_ranges) = diff_inline_bytes(
                old_line.trim_end_matches(['\n', '\r']),
                new_line.trim_end_matches(['\n', '\r']),
            );
            let ranges = if is_left { old_ranges } else { new_ranges };
            if !ranges.is_empty() {
                inline.insert(side_row, ranges);
            }
        }
        inline
    }

    pub(super) fn compute_diff_pair(
        &self,
        left_win: WindowId,
        right_win: WindowId,
    ) -> Option<Arc<DiffPairCache>> {
        let lw = self.windows.get(&left_win)?;
        let rw = self.windows.get(&right_win)?;
        let lb = self.buffers.get(&lw.buffer_id)?;
        let rb = self.buffers.get(&rw.buffer_id)?;
        #[cfg(test)]
        self.diff_compute_count
            .set(self.diff_compute_count.get() + 1);

        let old_text = lb.rope().to_string();
        let new_text = rb.rope().to_string();
        let old_lines = diff_line_count(&old_text);
        let new_lines = diff_line_count(&new_text);
        let hunks = compute_hunks(&old_text, &new_text);
        let aligned_rows = align_diff_rows(old_lines, new_lines, &hunks);

        let mut left_highlights = BTreeMap::new();
        let mut right_highlights = BTreeMap::new();
        let mut modified_pairs = Vec::new();
        let mut left_filler_before = BTreeMap::new();
        let mut right_filler_before = BTreeMap::new();
        let mut pending_left_filler: u16 = 0;
        let mut pending_right_filler: u16 = 0;

        for ar in &aligned_rows {
            match (ar.left_row, ar.right_row, ar.kind) {
                (Some(lr), Some(rr), DiffRowKind::Equal) => {
                    if pending_left_filler > 0 {
                        left_filler_before.insert(lr, pending_left_filler);
                        pending_left_filler = 0;
                    }
                    if pending_right_filler > 0 {
                        right_filler_before.insert(rr, pending_right_filler);
                        pending_right_filler = 0;
                    }
                }
                (Some(lr), Some(rr), DiffRowKind::Modified) => {
                    if pending_left_filler > 0 {
                        left_filler_before.insert(lr, pending_left_filler);
                        pending_left_filler = 0;
                    }
                    if pending_right_filler > 0 {
                        right_filler_before.insert(rr, pending_right_filler);
                        pending_right_filler = 0;
                    }
                    left_highlights.insert(lr, DiffRowKind::Modified);
                    right_highlights.insert(rr, DiffRowKind::Modified);
                    modified_pairs.push((lr, rr));
                }
                (Some(lr), None, DiffRowKind::Deleted) => {
                    if pending_left_filler > 0 {
                        left_filler_before.insert(lr, pending_left_filler);
                        pending_left_filler = 0;
                    }
                    left_highlights.insert(lr, DiffRowKind::Deleted);
                    pending_right_filler = pending_right_filler.saturating_add(1);
                }
                (None, Some(rr), DiffRowKind::Added) => {
                    if pending_right_filler > 0 {
                        right_filler_before.insert(rr, pending_right_filler);
                        pending_right_filler = 0;
                    }
                    right_highlights.insert(rr, DiffRowKind::Added);
                    pending_left_filler = pending_left_filler.saturating_add(1);
                }
                _ => {}
            }
        }

        Some(Arc::new(DiffPairCache {
            left_win,
            left_buf: lw.buffer_id,
            left_ver: lb.version(),
            right_win,
            right_buf: rw.buffer_id,
            right_ver: rb.version(),
            hunks,
            aligned_rows,
            left_highlights: Arc::new(left_highlights),
            right_highlights: Arc::new(right_highlights),
            modified_pairs,
            left_filler_before: Arc::new(left_filler_before),
            right_filler_before: Arc::new(right_filler_before),
            left_filler_eof: pending_left_filler,
            right_filler_eof: pending_right_filler,
        }))
    }
}

pub(super) fn map_diff_row(
    aligned: &[AlignedDiffRow],
    source_row: BufferRow,
    source_is_left: bool,
) -> Option<BufferRow> {
    let idx = aligned.iter().position(|r| {
        if source_is_left {
            r.left_row == Some(source_row)
        } else {
            r.right_row == Some(source_row)
        }
    })?;
    let get_sib = |r: &AlignedDiffRow| {
        if source_is_left {
            r.right_row
        } else {
            r.left_row
        }
    };
    if let Some(exact) = get_sib(&aligned[idx]) {
        return Some(exact);
    }
    if let Some(forward) = aligned[idx + 1..].iter().find_map(get_sib) {
        return Some(forward);
    }
    aligned[..idx].iter().rev().find_map(get_sib)
}
