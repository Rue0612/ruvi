//! Scratch buffers another part of Ruvi owns (a plugin transcript, decision
//! 0022) and rows docked at the bottom of a tab.
//!
//! A scratch buffer has no file, is never saved and never dirty, is left out
//! of buffer lists (`:ls`, `:bnext`) and refuses every change and undo from
//! the user; only its owner writes it, through [`EditorState::commit_scratch`].

use super::{BufferId, EditorState, InputEdit, TabId, Transaction, TxError};

impl EditorState {
    /// Makes buffer `id` a scratch buffer: its path is dropped and the user
    /// can no longer change it. Returns `false` when there is no such buffer.
    pub fn set_scratch(&mut self, id: BufferId) -> bool {
        let Some(buf) = self.buffers.get_mut(&id) else {
            return false;
        };
        buf.set_path(None);
        buf.mark_saved();
        self.scratch.insert(id);
        true
    }

    /// Whether buffer `id` is a scratch buffer.
    #[must_use]
    pub fn is_scratch(&self, id: BufferId) -> bool {
        self.scratch.contains(&id)
    }

    /// Open buffers the user sees in lists: every buffer but scratch ones.
    pub fn listed_buffer_ids(&self) -> impl Iterator<Item = BufferId> + '_ {
        self.buffers
            .keys()
            .copied()
            .filter(|id| !self.scratch.contains(id))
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
        if self.scratch.contains(&id)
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
}

#[cfg(test)]
#[path = "scratch_tests.rs"]
mod tests;
