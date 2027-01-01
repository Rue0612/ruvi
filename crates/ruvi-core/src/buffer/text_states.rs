//! Older and newer states of the text, for `:earlier` and `:later`: by
//! changes, by time and by saves. Which state a time leads to is Neovim's
//! choice, compared with the real one.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use super::Buffer;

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
    /// The changes that the text of a save ended with, and which save it was,
    /// counted from 1.
    saved: BTreeMap<u64, u64>,
    /// How many saves there were.
    saves: u64,
    /// The save that the text is at, or comes after.
    save: u64,
    /// The time, in seconds, that [`StateDistance::Seconds`] counts from:
    /// that of the last change made, undone or redone.
    now: u64,
}

impl StateLog {
    /// Notes a save of the text that ends with change `number`.
    pub(super) fn save(&mut self, number: u64) {
        self.saves += 1;
        self.save = self.saves;
        if number > 0 {
            self.saved.insert(number, self.saves);
        }
    }

    /// Forgets the changes, not the time.
    pub(super) fn forget_changes(&mut self) {
        self.saved.clear();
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

    /// Notes that change `number`, made at `made`, was undone or redone.
    pub(super) fn step(&mut self, number: u64, made: Option<u64>, undone: bool) {
        self.now = made.unwrap_or(self.now);
        if let Some(save) = self.saved.get(&number) {
            self.save = save - u64::from(undone);
        }
    }
}

impl Buffer {
    /// The number of the change ([`Buffer::change_number`]) that ends the text
    /// `distance` back, or further on. It counts every change, in the order
    /// they were made, also those that were undone before others were made.
    /// `None` when there is none there.
    #[must_use]
    pub fn change_at(&self, back: bool, distance: StateDistance) -> Option<u64> {
        let here = self.change_number();
        let newest = self.newest_change;
        let at_end = here == if back { 0 } else { newest };
        match distance {
            StateDistance::Changes(_) | StateDistance::Seconds(_) if at_end => None,
            StateDistance::Changes(count) => {
                let count = u64::try_from(count).unwrap_or(u64::MAX);
                Some(if back {
                    here.saturating_sub(count)
                } else {
                    here.saturating_add(count).min(newest)
                })
            }
            StateDistance::Seconds(0) | StateDistance::Saves(0) => Some(here),
            StateDistance::Seconds(secs) => self.change_in_time(back, secs),
            StateDistance::Saves(count) => {
                let count = u64::try_from(count).unwrap_or(u64::MAX);
                Some(self.change_at_save(back, count))
            }
        }
    }

    /// The change made closest to the time asked for: the older of two that
    /// are as close, and the furthest of those made in the same second. Going
    /// back undoes it too. Changes read from an undo file have no time and
    /// don't count.
    fn change_in_time(&self, back: bool, secs: u64) -> Option<u64> {
        let here = self.change_number();
        let now = self.states.now;
        let target = if back {
            now.saturating_sub(secs)
        } else {
            now.saturating_add(secs)
        };
        self.all_changes()
            .filter(|(entry, _)| (entry.number <= here) == back)
            .filter_map(|(entry, before)| Some((entry.made?, entry.number, before)))
            .min_by_key(|&(made, number, _)| {
                let furthest = if back { number } else { u64::MAX - number };
                (made.abs_diff(target), made, furthest)
            })
            .map(|(_, number, before)| if back { before } else { number })
    }

    /// The change that ends the text of the save `count` away, or the oldest
    /// or newest text when there is none.
    fn change_at_save(&self, back: bool, count: u64) -> u64 {
        let states = &self.states;
        let end = if back { 0 } else { self.newest_change };
        let target = if back {
            // Changes since the last save count as one.
            let unsaved = !states.saved.contains_key(&self.change_number());
            (states.save + u64::from(unsaved)).saturating_sub(count)
        } else {
            states.save.saturating_add(count)
        };
        let saves = states.saved.iter();
        saves
            .filter(|&(_, &save)| if back { save <= target } else { save >= target })
            .min_by_key(|&(_, &save)| save.abs_diff(target))
            .map_or(end, |(&number, _)| number)
    }
}

#[cfg(test)]
#[path = "text_states_tests.rs"]
mod tests;
