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
//! change under review, decision 0031), so nothing writes it to a file.

use std::collections::BTreeSet;

use compact_str::CompactString;

use super::{BufferId, EditorState, InputEdit, TabId, Transaction, TxError, WindowId};

/// The buffers no file backs.
#[derive(Clone, Debug, Default)]
pub(super) struct Unsaved {
    /// Scratch buffers: only their owner changes them.
    pub(super) scratch: BTreeSet<BufferId>,
    /// Draft buffers: the user changes them, nothing writes them.
    pub(super) drafts: BTreeSet<BufferId>,
}

/// Why a draft buffer cannot be written.
pub(super) const DRAFT_WRITE_ERROR: &str =
    "E382: Cannot write, this is a draft under review (accept it to keep it)";

impl EditorState {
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

    /// Whether buffer `id` is a draft buffer.
    #[must_use]
    pub fn is_draft(&self, id: BufferId) -> bool {
        self.unsaved.drafts.contains(&id)
    }

    /// A draft stays clean after every change, so no "save changes?" prompt
    /// and no `:wall` ever tries to write it.
    pub(super) fn keep_draft_clean(&mut self, id: BufferId) {
        if self.unsaved.drafts.contains(&id)
            && let Some(buf) = self.buffers.get_mut(&id)
        {
            buf.mark_saved();
        }
    }

    /// Open buffers the user sees in lists: every buffer but scratch and
    /// draft ones.
    pub fn listed_buffer_ids(&self) -> impl Iterator<Item = BufferId> + '_ {
        self.buffers
            .keys()
            .copied()
            .filter(|id| !self.unsaved.scratch.contains(id) && !self.unsaved.drafts.contains(id))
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
        let options = &mut win.options;
        options.number = false;
        options.relativenumber = false;
        options.signcolumn = false;
        options.foldcolumn = false;
        if let Some(buf) = self.buffers.get(&win.buffer_id) {
            super::rebuild_window_display_map(win, buf);
        }
        true
    }

    /// Makes window `win` use the keys of filetype `filetype` (`None`: its
    /// buffer's own), whatever buffer it shows: the map tab keeps its keys
    /// while it shows a node's code (decision 0031). Returns `false` when
    /// there is no such window.
    pub fn set_window_key_filetype(
        &mut self,
        win: WindowId,
        filetype: Option<CompactString>,
    ) -> bool {
        let Some(window) = self.windows.get_mut(&win) else {
            return false;
        };
        window.key_filetype = filetype;
        true
    }

    /// The filetype whose keys the active window uses: the one set with
    /// [`Self::set_window_key_filetype`], else its buffer's.
    #[must_use]
    pub fn active_key_filetype(&self) -> Option<&str> {
        self.active_window()
            .key_filetype
            .as_deref()
            .or_else(|| self.active_buffer().filetype())
    }
}

#[cfg(test)]
#[path = "scratch_tests.rs"]
mod tests;
