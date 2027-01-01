//! Scratch buffers another part of Ruvi owns (a plugin transcript, decision
//! 0022), rows docked at the bottom of a tab, the label a tab's owner
//! names it by and the bare gutter of a transcript window.
//!
//! A scratch buffer has no file, is never saved and never dirty, is left out
//! of buffer lists (`:ls`, `:bnext`) and refuses every change and undo from
//! the user; only its owner writes it, through [`EditorState::commit_scratch`].
//!
//! A draft buffer is the same, except that the user edits it like any other
//! buffer: it holds text that is not the user's yet (a plugin's proposed
//! change under review, decision 0031), so nothing writes it to a file. One
//! that is returned goes back to its owner when the user writes it, with
//! [`EditorState::take_returned`]; until then it counts as not written.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    BufferId, BufferRow, EditorState, InputEdit, TabId, Transaction, TxError, WindowId,
    WindowOptions, WindowState,
};
use crate::buffer::Buffer;
use crate::coords::{ByteIdx, CharIdx};
use crate::diff::{DiffHunk, compute_hunks};
use crate::file_lines::line_count;
use crate::tx::{ChangeSet, Edit, TxOrigin};

/// Search matches as byte ranges per buffer row.
pub type SearchRows = BTreeMap<BufferRow, Vec<(usize, usize)>>;

/// The buffers no file backs.
#[derive(Clone, Debug, Default)]
pub(super) struct Unsaved {
    /// Scratch buffers: only their owner changes them.
    pub(super) scratch: BTreeSet<BufferId>,
    /// Draft buffers: the user changes them, nothing writes them.
    pub(super) drafts: BTreeSet<BufferId>,
    /// The drafts that writing returns to their owner.
    pub(super) returned: BTreeSet<BufferId>,
    /// Those of them that the user wrote, until their owner takes them.
    pub(super) written: BTreeSet<BufferId>,
    /// What scratch and draft buffers show where a file name goes.
    pub(super) names: BTreeMap<BufferId, String>,
    /// Scratch buffers that stand for a view ruvi draws (a plugin's chat):
    /// the statusline shows only their name, no file details.
    pub(super) views: BTreeSet<BufferId>,
    /// File buffers that no window has shown yet.
    pub(super) unseen: BTreeSet<BufferId>,
    /// The file opened last to be looked at, in the preview tab
    /// ([`EditorState::is_preview`]).
    pub(super) preview: Option<BufferId>,
    /// Files the user asked to keep open ([`EditorState::pin`]).
    pub(super) kept: BTreeSet<BufferId>,
}

/// Why a draft buffer cannot be written.
pub(super) const DRAFT_WRITE_ERROR: &str =
    "E382: Cannot write, this is a draft under review (accept it to keep it)";

impl EditorState {
    /// Adds a buffer with `text` that no window shows yet. Its owner makes it
    /// a scratch or a draft buffer.
    pub fn add_unsaved(&mut self, text: &str) -> BufferId {
        let id = BufferId(self.next_buffer_id);
        self.next_buffer_id = self.next_buffer_id.saturating_add(1);
        let mut buf = Buffer::from_text(text);
        buf.mark_saved();
        self.buffers.insert(id, buf);
        id
    }

    /// Makes buffer `id` a scratch buffer: its path is dropped and the user
    /// can no longer change it. Returns `false` when there is no such buffer.
    pub fn set_scratch(&mut self, id: BufferId) -> bool {
        let Some(buf) = self.buffers.get_mut(&id) else {
            return false;
        };
        buf.set_path(None);
        buf.mark_saved();
        self.unsaved.scratch.insert(id);
        true
    }

    /// The search matches shown in the active buffer, as byte ranges per
    /// row, and the match the search is on: what a view ruvi draws over a
    /// scratch buffer (a plugin's chat) highlights.
    #[must_use]
    pub fn search_matches(&self) -> (&SearchRows, Option<(BufferRow, usize, usize)>) {
        let (row, byte_col) = self.cursor_row_byte_col();
        (&self.search_highlights, self.search_match_at(row, byte_col))
    }

    /// Whether buffer `id` is a scratch buffer.
    #[must_use]
    pub fn is_scratch(&self, id: BufferId) -> bool {
        self.unsaved.scratch.contains(&id)
    }

    /// Makes buffer `id` a draft buffer: its path is dropped, it is never
    /// written and never dirty, and the user can still change it. Returns
    /// `false` when there is no such buffer.
    pub fn set_draft(&mut self, id: BufferId) -> bool {
        let Some(buf) = self.buffers.get_mut(&id) else {
            return false;
        };
        buf.set_path(None);
        buf.mark_saved();
        self.unsaved.drafts.insert(id);
        true
    }

    /// Makes buffer `id` a draft that `:w` gives back to its owner. Returns
    /// `false` when there is no such buffer.
    pub fn set_returned_draft(&mut self, id: BufferId) -> bool {
        self.set_draft(id) && self.unsaved.returned.insert(id)
    }

    /// Whether `:w` gives buffer `id` back to its owner.
    #[must_use]
    pub fn is_returned_draft(&self, id: BufferId) -> bool {
        self.unsaved.returned.contains(&id)
    }

    /// Takes a draft that the user wrote, one at each call.
    pub fn take_returned(&mut self) -> Option<BufferId> {
        self.unsaved.written.pop_first()
    }

    /// Notes that the user wrote draft `id`, when writing returns it.
    pub(super) fn return_draft(&mut self, id: BufferId) -> bool {
        let returned = self.unsaved.returned.contains(&id);
        if returned && let Some(buf) = self.buffers.get_mut(&id) {
            buf.mark_saved();
            self.unsaved.written.insert(id);
        }
        returned
    }

    /// Whether buffer `id` is a draft buffer.
    #[must_use]
    pub fn is_draft(&self, id: BufferId) -> bool {
        self.unsaved.drafts.contains(&id)
    }

    /// Names scratch or draft buffer `id` (for example after the file it
    /// shows) where the statusline, the winbar and the tab's label show a
    /// file name; `None` goes back to `[No Name]`. The name is only shown:
    /// the buffer still has no file and is never written. Returns `false`
    /// when `id` is not a scratch or draft buffer.
    pub fn set_unsaved_name(&mut self, id: BufferId, name: Option<String>) -> bool {
        if !self.is_scratch(id) && !self.is_draft(id) {
            return false;
        }
        match name {
            Some(name) => self.unsaved.names.insert(id, name),
            None => self.unsaved.names.remove(&id),
        };
        true
    }

    /// Marks scratch buffer `id` as standing for a view ruvi draws, so the
    /// statusline shows only its name. Returns `false` when `id` is not a
    /// scratch buffer.
    pub fn set_view_buffer(&mut self, id: BufferId) -> bool {
        if !self.is_scratch(id) {
            return false;
        }
        self.unsaved.views.insert(id);
        true
    }

    /// Whether buffer `id` stands for a view ruvi draws.
    #[must_use]
    pub fn is_view_buffer(&self, id: BufferId) -> bool {
        self.unsaved.views.contains(&id)
    }

    /// The name scratch or draft buffer `id` shows in place of a file name.
    #[must_use]
    pub fn unsaved_name(&self, id: BufferId) -> Option<&str> {
        self.unsaved.names.get(&id).map(String::as_str)
    }

    /// What buffer `id` shows where a file name goes: its file, else the
    /// name its owner gave it.
    pub(super) fn shown_file_name(&self, id: BufferId) -> Option<String> {
        let path = self.buffers.get(&id)?.path();
        path.map(|p| p.display().to_string())
            .or_else(|| self.unsaved_name(id).map(str::to_owned))
    }

    /// A draft stays clean after every change, so no "save changes?" prompt
    /// and no `:wall` ever tries to write it.
    pub(super) fn keep_draft_clean(&mut self, id: BufferId) {
        if self.unsaved.drafts.contains(&id)
            && !self.unsaved.returned.contains(&id)
            && let Some(buf) = self.buffers.get_mut(&id)
        {
            buf.mark_saved();
        }
    }

    /// Open buffers the user sees in lists: every buffer but scratch and
    /// draft ones, and files no window has shown.
    pub fn listed_buffer_ids(&self) -> impl Iterator<Item = BufferId> + '_ {
        self.buffers.keys().copied().filter(|id| {
            let Unsaved {
                scratch,
                drafts,
                unseen,
                ..
            } = &self.unsaved;
            ![scratch, drafts, unseen].iter().any(|set| set.contains(id))
        })
    }

    /// The owner's change to a scratch buffer (or any buffer): applied like
    /// [`Self::commit_buffer`], and a scratch buffer stays clean.
    ///
    /// # Errors
    /// Those of [`Self::commit_buffer`], except [`TxError::NotModifiable`].
    pub fn commit_scratch(
        &mut self,
        id: BufferId,
        tx: Transaction,
    ) -> Result<Vec<InputEdit>, TxError> {
        let edits = self.commit_buffer_unchecked(id, tx)?;
        if self.unsaved.scratch.contains(&id)
            && let Some(buf) = self.buffers.get_mut(&id)
        {
            buf.mark_saved();
        }
        Ok(edits)
    }

    /// Makes `text` the text of scratch or draft buffer `id`, as its owner:
    /// only the lines that differ change, so cursors stay on their lines, and
    /// undo starts from here, since what came before is out of date.
    ///
    /// # Errors
    /// [`TxError::NotModifiable`] for any other buffer.
    pub fn rewrite_unsaved(&mut self, id: BufferId, text: &str) -> Result<(), TxError> {
        if !self.is_scratch(id) && !self.is_draft(id) {
            return Err(TxError::NotModifiable);
        }
        let Some(rope) = self.buffers.get(&id).map(|buf| buf.rope().clone()) else {
            return Err(TxError::NotModifiable);
        };
        let old = rope.to_string();
        // Where each line starts, and the end.
        let starts: Vec<usize> = std::iter::once(0)
            .chain(old.split_inclusive('\n').scan(0, |at, line| {
                *at += line.len();
                Some(*at)
            }))
            .collect();
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let hunks = compute_hunks(&old, text);
        let edits: Vec<Edit> = hunks
            .iter()
            .map(|hunk| {
                Edit::new(
                    ByteIdx(starts[hunk.old_start]),
                    ByteIdx(starts[hunk.old_start + hunk.old_count]),
                    lines[hunk.new_start..hunk.new_start + hunk.new_count].concat(),
                )
            })
            .collect();
        if edits.is_empty() {
            return Ok(());
        }
        let changes = ChangeSet::from_edits(edits, &rope)?;
        let tx = Transaction::new(changes, None, None, None, TxOrigin::External);
        let rows: Vec<(WindowId, usize, usize)> = self
            .windows
            .values()
            .filter(|win| win.buffer_id == id)
            .map(|win| {
                let row = rope.char_to_line(win.cursor.0.min(rope.len_chars()));
                (win.id, row, win.cursor.0 - rope.line_to_char(row))
            })
            .collect();
        self.commit_scratch(id, tx)?;
        for (win, row, col) in rows {
            self.put_window_cursor(win, row_after(&hunks, row), col);
        }
        if let Some(buf) = self.buffers.get_mut(&id) {
            buf.forget_undo();
        }
        Ok(())
    }

    /// Puts the cursor of window `win` on `row`, at most `col` characters in.
    fn put_window_cursor(&mut self, win: WindowId, row: usize, col: usize) {
        let Some(win) = self.windows.get_mut(&win) else {
            return;
        };
        let Some(rope) = self.buffers.get(&win.buffer_id).map(Buffer::rope) else {
            return;
        };
        let row = row.min(line_count(rope).saturating_sub(1));
        let line = rope.line(row);
        let ends = line.chars().filter(|c| matches!(c, '\n' | '\r')).count();
        let last = (line.len_chars() - ends).saturating_sub(1);
        win.cursor = CharIdx(rope.line_to_char(row) + col.min(last));
    }

    /// Rows kept free at the bottom of tab `tab`, below its windows, for a
    /// docked box the frontend draws.
    #[must_use]
    pub fn tab_dock_rows(&self, tab: TabId) -> u16 {
        self.dock_rows.get(&tab).copied().unwrap_or(0)
    }

    /// Keeps `rows` rows free at the bottom of tab `tab` (`0` frees them).
    /// Returns whether the value changed.
    pub fn set_tab_dock_rows(&mut self, tab: TabId, rows: u16) -> bool {
        let before = self.tab_dock_rows(tab);
        if rows == 0 {
            self.dock_rows.remove(&tab);
        } else {
            self.dock_rows.insert(tab, rows);
        }
        before != rows
    }

    /// Names tab `tab` on the tabline with `label` in place of its active
    /// buffer's name (`None` goes back to the buffer's name). Returns
    /// whether the tab exists.
    pub fn set_tab_label(&mut self, tab: TabId, label: Option<String>) -> bool {
        let Some(page) = self.tab_pages.get_mut(&tab) else {
            return false;
        };
        page.label = label;
        true
    }

    /// Hides the line numbers, sign column and fold column of `window`, for
    /// a window that shows a transcript rather than code. Returns whether
    /// the window exists.
    pub fn hide_window_gutter(&mut self, window: WindowId) -> bool {
        let Some(win) = self.windows.get_mut(&window) else {
            return false;
        };
        win.gutter_hidden = true;
        win.hide_gutter();
        if let Some(buf) = self.buffers.get(&win.buffer_id) {
            super::rebuild_window_display_map(win, buf);
        }
        true
    }

    /// Gives window `win` the keys of filetype `layer` on top of its
    /// buffer's (`None`: its buffer's alone), whatever buffer it shows: the
    /// map tab keeps its keys while it shows a node's code (decision 0031).
    /// Returns `false` when there is no such window.
    pub fn set_window_key_layer(&mut self, win: WindowId, layer: Option<String>) -> bool {
        let Some(window) = self.windows.get_mut(&win) else {
            return false;
        };
        window.key_layer = layer;
        true
    }

    /// The key layer of the active window, set with
    /// [`Self::set_window_key_layer`].
    #[must_use]
    pub fn active_key_layer(&self) -> Option<&str> {
        self.active_window().key_layer.as_deref()
    }
}

/// Where row `row` of the old text is after `hunks`. A changed row goes to the
/// line that took its place.
fn row_after(hunks: &[DiffHunk], row: usize) -> usize {
    let Some(hunk) = hunks.iter().rev().find(|h| h.old_start <= row) else {
        return row;
    };
    let into = row - hunk.old_start;
    if into < hunk.old_count {
        return hunk.new_start + into.min(hunk.new_count.saturating_sub(1));
    }
    hunk.new_start + hunk.new_count + (into - hunk.old_count)
}

impl WindowState {
    /// Turns off the gutter options of a transcript window.
    pub(super) fn hide_gutter(&mut self) {
        self.options.number = false;
        self.options.relativenumber = false;
        self.options.signcolumn = false;
        self.options.foldcolumn = false;
    }

    /// Gives a window that showed a transcript the gutter of `defaults` back,
    /// for when another buffer takes its place.
    pub(super) fn restore_gutter(&mut self, defaults: &WindowOptions) {
        if std::mem::take(&mut self.gutter_hidden) {
            self.options.number = defaults.number;
            self.options.relativenumber = defaults.relativenumber;
            self.options.signcolumn = defaults.signcolumn;
            self.options.foldcolumn = defaults.foldcolumn;
        }
    }
}

#[cfg(test)]
#[path = "scratch_tests.rs"]
mod tests;
