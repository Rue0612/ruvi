//! Older and newer states of the text, for `:earlier` and `:later`: by
//! changes, by time and by saves. Which state a time leads to is Neovim's
//! choice, compared with the real one.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{Buffer, UndoEntry};

/// How far `:earlier` and `:later` go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StateDistance {
    /// That many changes, as `u` counts them.
    Changes(usize),
    /// To the change made closest to that many seconds away.
    Seconds(u64),
    /// That many saves of the file.
    Saves(usize),
}

/// What a buffer knows about the times and the saves of its text. It lives
/// in memory only.
#[derive(Clone, Debug, Default)]
pub(super) struct StateLog {
    /// The states the file was read or saved in.
    saved: BTreeSet<u64>,
    /// The time, in seconds, that [`StateDistance::Seconds`] counts from:
    /// that of the last change made, undone or redone.
    now: u64,
}

impl StateLog {
    pub(super) fn save(&mut self, state: u64) {
        self.saved.insert(state);
    }

    /// Notes a change and returns its time.
    pub(super) fn change(&mut self) -> u64 {
        let made = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        // As Neovim has it: the text is one second newer than its change.
        self.now = made + 1;
        made
    }

    /// Notes that a change made at `made` was undone or redone.
    pub(super) fn step(&mut self, made: Option<u64>) {
        self.now = made.unwrap_or(self.now);
    }
}

impl Buffer {
    /// How many changes to undo to get `distance` back.
    #[must_use]
    pub fn changes_back(&self, distance: StateDistance) -> usize {
        let depth = self.undo_stack.len();
        let steps = match distance {
            StateDistance::Changes(count) => count,
            StateDistance::Seconds(0) | StateDistance::Saves(0) => 0,
            StateDistance::Seconds(secs) => {
                let target = self.states.now.saturating_sub(secs);
                let newest_first = self.undo_stack.iter().rev();
                closest(newest_first, target).map_or(0, |index| index + 1)
            }
            StateDistance::Saves(count) => (1..=depth)
                .filter(|steps| {
                    let undone = &self.undo_stack[depth - steps];
                    self.states.saved.contains(&undone.state_before)
                })
                .nth(count - 1)
                .unwrap_or(depth),
        };
        steps.min(depth)
    }

    /// How many changes to redo to get `distance` further.
    #[must_use]
    pub fn changes_ahead(&self, distance: StateDistance) -> usize {
        let depth = self.redo_stack.len();
        let steps = match distance {
            StateDistance::Changes(count) => count,
            StateDistance::Seconds(0) | StateDistance::Saves(0) => 0,
            StateDistance::Seconds(secs) => {
                let target = self.states.now.saturating_add(secs);
                let oldest_first = self.redo_stack.iter().rev();
                closest(oldest_first, target).map_or(0, |index| index + 1)
            }
            StateDistance::Saves(count) => (1..=depth)
                .filter(|steps| {
                    // An entry to redo starts at the state it leads to.
                    let redone = &self.redo_stack[depth - steps];
                    self.states.saved.contains(&redone.state_before)
                })
                .nth(count - 1)
                .unwrap_or(depth),
        };
        steps.min(depth)
    }
}

/// The place of the entry made closest to `target`: the older of two that are
/// as close, and the last of those made in the same second. Entries read from
/// an undo file have no time and don't count.
fn closest<'a>(entries: impl Iterator<Item = &'a UndoEntry>, target: u64) -> Option<usize> {
    entries
        .enumerate()
        .filter_map(|(index, entry)| Some((index, entry.made?)))
        .min_by_key(|&(index, made)| (made.abs_diff(target), made, std::cmp::Reverse(index)))
        .map(|(index, _)| index)
}

#[cfg(test)]
#[path = "text_states_tests.rs"]
mod tests;
