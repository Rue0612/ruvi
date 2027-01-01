//! The changes that were undone before others took their place. They stay
//! until the file closes, so that every text it had can come back (decision
//! 0146).

use super::{Buffer, UndoEntry};

/// Undone changes that the redo stack gave way to.
#[derive(Clone, Debug)]
pub(super) struct Branch {
    /// The number of the change they were made after; 0 is the first text.
    after: u64,
    /// As a redo stack: the last one comes back first.
    entries: Vec<UndoEntry>,
}

/// What brings the text one step closer to another of its states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoStep {
    /// Undo the last change.
    Undo,
    /// Redo the next one.
    Redo,
}

impl Buffer {
    /// The number of the change the text ends with, counted from 1 as they
    /// were made. 0 is the text before any.
    #[must_use]
    pub fn change_number(&self) -> u64 {
        self.undo_stack.last().map_or(0, |entry| entry.number)
    }

    /// The number of the newest change, undone or not.
    #[must_use]
    pub const fn newest_change_number(&self) -> u64 {
        self.newest_change
    }

    /// The next step to the text as change `number` left it, or `None` when it
    /// is there or no change has that number. The next [`Buffer::redo`] goes
    /// that way.
    pub fn step_to_change(&mut self, number: u64) -> Option<UndoStep> {
        let has = |entries: &[UndoEntry], number| entries.iter().any(|e| e.number == number);
        let mut target = number;
        loop {
            let here = self.change_number();
            if target == here {
                return None;
            }
            if has(&self.redo_stack, target) {
                return Some(UndoStep::Redo);
            }
            if target == 0 || has(&self.undo_stack, target) {
                return Some(UndoStep::Undo);
            }
            let on = |branch: &Branch| has(&branch.entries, target);
            let index = self.branches.iter().position(on)?;
            if self.branches[index].after == here {
                let branch = self.branches.swap_remove(index);
                self.set_undone_aside();
                self.redo_stack = branch.entries;
                return Some(UndoStep::Redo);
            }
            // First to where that branch starts.
            target = self.branches[index].after;
        }
    }

    /// Makes a branch of what could be redone.
    pub(super) fn set_undone_aside(&mut self) {
        if !self.redo_stack.is_empty() {
            self.branches.push(Branch {
                after: self.change_number(),
                entries: std::mem::take(&mut self.redo_stack),
            });
        }
    }

    /// Every change, with the number of the one it was made after.
    pub(super) fn all_changes(&self) -> impl Iterator<Item = (&UndoEntry, u64)> {
        let undone = self.branches.iter().map(|b| (b.after, &b.entries));
        let undone = undone.chain([(self.change_number(), &self.redo_stack)]);
        follow(0, self.undo_stack.iter())
            .chain(undone.flat_map(|(after, entries)| follow(after, entries.iter().rev())))
    }

    /// Whether `change` is undone, and can still come back.
    pub(super) fn is_undone(&self, change: u64) -> bool {
        let branches = self.branches.iter().flat_map(|branch| &branch.entries);
        // An entry to redo starts at the state it leads to.
        let mut undone = self.redo_stack.iter().chain(branches);
        undone.any(|entry| entry.state_before == change)
    }
}

/// `entries`, each with the number of the one before it.
fn follow<'a>(
    after: u64,
    entries: impl Iterator<Item = &'a UndoEntry>,
) -> impl Iterator<Item = (&'a UndoEntry, u64)> {
    entries.scan(after, |before, entry| {
        Some((entry, std::mem::replace(before, entry.number)))
    })
}

#[cfg(test)]
#[path = "undo_tree_tests.rs"]
mod tests;
