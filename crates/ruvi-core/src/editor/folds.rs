//! Folds: the fold ranges from Tree-sitter and the folds each window closed.

use super::*;

impl EditorState {
    /// Tree-sitter fold ranges for buffer `id` (as of the last [`EditorState::sync_syntax`]).
    #[cfg(feature = "treesitter")]
    #[must_use]
    pub fn fold_ranges(&self, id: BufferId) -> Vec<crate::treesitter::FoldRange> {
        self.buffers.get(&id).map_or_else(Vec::new, |b| {
            self.syntax_map.fold_ranges(id, b.rope()).to_vec()
        })
    }

    /// Fold ranges of the active buffer as `(start_row, end_row)`.
    #[cfg_attr(
        not(feature = "treesitter"),
        expect(clippy::unused_self, reason = "uses `self` with tree-sitter")
    )]
    pub(super) fn active_fold_ranges(&self) -> Vec<(usize, usize)> {
        #[cfg(feature = "treesitter")]
        {
            self.fold_ranges(self.active_buffer_id())
                .into_iter()
                .map(|f| (f.start_row, f.end_row))
                .collect()
        }
        #[cfg(not(feature = "treesitter"))]
        {
            Vec::new()
        }
    }

    /// The outermost closed fold of the active window containing buffer
    /// `row`, as `(start_row, end_row)`. The whole range shows as one line.
    #[must_use]
    pub fn closed_fold_at(&self, row: usize) -> Option<(usize, usize)> {
        outermost_closed_fold(self.closed_folds(), row)
    }

    /// Closed folds of the active window, as `(start_row, end_row)`.
    #[must_use]
    pub fn closed_folds(&self) -> &[(usize, usize)] {
        let win = &self.windows[&self.active_window];
        live_closed_folds(win, &self.buffers[&win.buffer_id])
    }

    /// `zc`: closes `count` levels of folds around the cursor line, innermost
    /// first. Returns `false` when there is no fold to close (`E490`).
    pub fn fold_close(&mut self, count: usize) -> bool {
        let row = self.cursor_row_byte_col().0.0;
        let ranges = self.active_fold_ranges();
        self.edit_closed_folds(|closed| {
            let mut changed = false;
            for _ in 0..count.max(1) {
                let next = ranges
                    .iter()
                    .filter(|&&(s, e)| s <= row && row <= e && !closed.contains(&(s, e)))
                    .min_by_key(|&&(s, e)| e - s)
                    .copied();
                let Some(fold) = next else { break };
                closed.push(fold);
                changed = true;
            }
            changed
        })
    }

    /// `zo`: opens `count` levels of closed folds around the cursor line,
    /// outermost first. Returns `false` when no fold was found (`E490`).
    pub fn fold_open(&mut self, count: usize) -> bool {
        let row = self.cursor_row_byte_col().0.0;
        let any_fold = self
            .active_fold_ranges()
            .iter()
            .any(|&(s, e)| s <= row && row <= e);
        let opened = self.edit_closed_folds(|closed| {
            let mut changed = false;
            for _ in 0..count.max(1) {
                let Some(fold) = outermost_closed_fold(closed, row) else {
                    break;
                };
                closed.retain(|&f| f != fold);
                changed = true;
            }
            changed
        });
        opened || any_fold
    }

    /// `za`: opens the closed fold under the cursor, or closes the innermost
    /// open one. Returns `false` when there is no fold (`E490`).
    pub fn fold_toggle(&mut self, count: usize) -> bool {
        let row = self.cursor_row_byte_col().0.0;
        if self.closed_fold_at(row).is_some() {
            self.fold_open(count)
        } else {
            self.fold_close(count)
        }
    }

    /// Closes rows `start..=end` as one fold in the active window, whether
    /// or not the syntax tree has such a fold (like Vim's `:{range}fold`, but
    /// forgotten once opened). Ranges of fewer than two rows are ignored.
    pub fn close_fold_range(&mut self, start: usize, end: usize) {
        let last = self.active_buffer().len_lines().saturating_sub(1);
        let end = end.min(last);
        if start >= end {
            return;
        }
        self.edit_closed_folds(|closed| {
            if closed.contains(&(start, end)) {
                return false;
            }
            closed.push((start, end));
            closed.sort_unstable();
            true
        });
    }

    /// `zR`: opens every fold in the active window.
    pub fn fold_open_all(&mut self) {
        self.edit_closed_folds(|closed| {
            let changed = !closed.is_empty();
            closed.clear();
            changed
        });
    }

    /// `zM`: closes every fold in the active window.
    pub fn fold_close_all(&mut self) {
        let ranges = self.active_fold_ranges();
        self.edit_closed_folds(|closed| {
            let missing: Vec<_> = ranges
                .iter()
                .filter(|f| !closed.contains(f))
                .copied()
                .collect();
            closed.extend_from_slice(&missing);
            closed.sort_unstable();
            !missing.is_empty()
        });
    }

    /// Applies `f` to the active window's closed folds and refreshes the view
    /// when it reports a change. Returns what `f` returned.
    pub(super) fn edit_closed_folds(
        &mut self,
        f: impl FnOnce(&mut Vec<(usize, usize)>) -> bool,
    ) -> bool {
        let bid = self.active_buffer_id();
        let win = self.windows.get_mut(&self.active_window).unwrap();
        if win.folds_buffer_version != self.buffers[&bid].version() {
            // Folds not yet moved to follow an edit can't be trusted.
            win.closed_folds.clear();
        }
        if !f(&mut win.closed_folds) {
            return false;
        }
        let old_top = win.top_visual_row;
        win.fold_version += 1;
        let buf = &self.buffers[&bid];
        win.folds_buffer_version = buf.version();
        rebuild_window_display_map(win, buf);
        ensure_cursor_visible_in_window(win, buf);
        self.sync_scrollbind_from_active(old_top);
        true
    }

    /// Clicking the fold marker on `row` of the active window: opens the
    /// closed fold starting there, or closes the fold starting there.
    /// Returns `false` when no fold starts on `row`.
    pub fn toggle_fold_starting_at(&mut self, row: usize) -> bool {
        if let Some(fold) = self.closed_fold_at(row).filter(|&(s, _)| s == row) {
            return self.edit_closed_folds(|closed| {
                closed.retain(|&f| f != fold);
                true
            });
        }
        let start_here = self
            .active_fold_ranges()
            .into_iter()
            .filter(|&(s, _)| s == row)
            .max_by_key(|&(s, e)| e - s);
        let Some(fold) = start_here else {
            return false;
        };
        self.edit_closed_folds(|closed| {
            closed.push(fold);
            closed.sort_unstable();
            true
        })
    }
}

/// `win`'s closed folds, or none while they lag behind an edit of `buf`.
pub(super) fn live_closed_folds<'a>(win: &'a WindowState, buf: &Buffer) -> &'a [(usize, usize)] {
    if win.folds_buffer_version == buf.version() {
        &win.closed_folds
    } else {
        &[]
    }
}

/// The outermost fold in `closed` containing `row`.
pub(super) fn outermost_closed_fold(
    closed: &[(usize, usize)],
    row: usize,
) -> Option<(usize, usize)> {
    closed
        .iter()
        .filter(|&&(s, e)| s <= row && row <= e)
        .max_by_key(|&&(s, e)| (std::cmp::Reverse(s), e))
        .copied()
}

/// Buffer edits forwarded from commit, undo, redo, or disk reload.
#[derive(Clone, Copy, Debug)]
pub(super) enum BufferEdits<'a> {
    /// Sequential incremental edits applied to the buffer.
    Incremental(&'a [InputEdit]),
    /// Wholesale buffer replacement (e.g. reload from disk).
    Reset,
}

/// Moves closed folds to follow buffer edits: folds below an edit shift by
/// the lines it added or removed, folds around it grow or shrink, and folds
/// the edit cuts across (or a wholesale reset) are dropped.
///
/// Returns `true` if `closed` changed.
pub(super) fn shift_closed_folds(
    closed: &mut Vec<(usize, usize)>,
    edits: BufferEdits<'_>,
    line_count: usize,
) -> bool {
    if closed.is_empty() {
        return false;
    }
    let before = closed.clone();
    let BufferEdits::Incremental(edits) = edits else {
        closed.clear();
        return true;
    };
    for edit in edits {
        let first = edit.start_position.row;
        let old_last = edit.old_end_position.row;
        let new_last = edit.new_end_position.row;
        // An edit ending at column 0 of a row leaves that row's text alone.
        let ends_before =
            |row: usize| old_last < row || (old_last == row && edit.old_end_position.column == 0);
        let shift = |row: usize| (row + new_last).checked_sub(old_last);
        closed.retain_mut(|(s, e)| {
            if ends_before(*s) {
                // Entirely above the fold.
                match (shift(*s), shift(*e)) {
                    (Some(ns), Some(ne)) => {
                        (*s, *e) = (ns, ne);
                        true
                    }
                    _ => false,
                }
            } else if first > *e {
                true
            } else if first >= *s && old_last <= *e {
                // Inside the fold.
                match shift(*e) {
                    Some(ne) if ne > *s => {
                        *e = ne;
                        true
                    }
                    _ => false,
                }
            } else {
                false
            }
        });
    }
    closed.retain(|&(s, e)| s < e && e < line_count);
    closed.sort_unstable();
    closed.dedup();
    *closed != before
}

/// The closed fold line for rows `start..=end` (see [`crate::foldtext`]).
pub(super) fn fold_text(buf: &Buffer, start: usize, end: usize) -> crate::foldtext::FoldText {
    let line = |row: usize| {
        buf.rope()
            .get_line(row)
            .map(|l| l.to_string())
            .unwrap_or_default()
    };
    crate::foldtext::FoldText::new(&line(start), &line(end))
}
