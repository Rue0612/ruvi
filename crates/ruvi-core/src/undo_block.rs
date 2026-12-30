//! One undo step for a command that makes many changes (`:g`, `:norm`, `|`).

use crate::buffer::Buffer;
use crate::tx::InputEdit;

/// While it is open, every change to the buffer joins one undo step, and the
/// edits are kept for whoever follows lines through them.
#[derive(Clone, Debug, Default)]
pub(crate) struct UndoBlock {
    /// The buffer's state after the last change of the block.
    last_state: Option<u64>,
    edits: Vec<InputEdit>,
}

impl UndoBlock {
    /// Whether a change belongs to the undo step that led to `top_state`. An
    /// undo inside the block takes that step away, so the next change starts
    /// another.
    pub(crate) fn joins(block: Option<&Self>, top_state: u64) -> bool {
        block.is_some_and(|block| block.last_state == Some(top_state))
    }

    pub(crate) fn note(&mut self, state: u64, edits: &[InputEdit]) {
        self.last_state = Some(state);
        self.journal(edits);
    }

    pub(crate) fn journal(&mut self, edits: &[InputEdit]) {
        self.edits.extend_from_slice(edits);
    }

    pub(crate) fn take_edits(&mut self) -> Vec<InputEdit> {
        std::mem::take(&mut self.edits)
    }
}

impl Buffer {
    /// Makes one undo step of every change until [`Buffer::end_undo_block`].
    /// Returns `false` when a block is already open: its owner ends it.
    pub fn begin_undo_block(&mut self) -> bool {
        let opens = self.undo_block_mut().is_none();
        if opens {
            *self.undo_block_mut() = Some(UndoBlock::default());
        }
        opens
    }

    /// [`Buffer::begin_undo_block`], where the last undo step joins too.
    pub(crate) fn begin_undo_block_at_last_step(&mut self) -> bool {
        let last_state = Some(self.last_change());
        let opens = self.begin_undo_block();
        if opens && let Some(block) = self.undo_block_mut() {
            block.last_state = last_state;
        }
        opens
    }

    /// Ends the block that [`Buffer::begin_undo_block`] opened.
    pub fn end_undo_block(&mut self) {
        *self.undo_block_mut() = None;
    }

    /// The edits made since the block opened or since the last call, oldest
    /// first, each in the coordinates the ones before it left.
    pub fn take_undo_block_edits(&mut self) -> Vec<InputEdit> {
        self.undo_block_mut()
            .as_mut()
            .map(UndoBlock::take_edits)
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "undo_block_tests.rs"]
mod tests;
