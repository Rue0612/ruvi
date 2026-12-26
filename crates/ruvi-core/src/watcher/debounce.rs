//! Deterministic debounce queue for watch events.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::{WatchCategory, WatchEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingEntry {
    removed: bool,
    deadline: Instant,
}

/// Deterministic, non-polling debounce queue for filesystem watch events.
///
/// Repeated events for the same `(WatchCategory, PathBuf)` coalesce and refresh
/// the deadline to `now + debounce`. When empty, [`DebounceQueue::next_deadline`]
/// returns `None` so event loops can sleep with `0.0%` idle CPU.
#[derive(Clone, Debug)]
pub struct DebounceQueue {
    debounce: Duration,
    pending: BTreeMap<(WatchCategory, PathBuf), PendingEntry>,
}

impl DebounceQueue {
    /// Creates an empty [`DebounceQueue`] with the given `debounce` duration.
    #[must_use]
    pub fn new(debounce: Duration) -> Self {
        Self {
            debounce,
            pending: BTreeMap::new(),
        }
    }

    /// Returns the configured debounce duration.
    #[must_use]
    pub const fn debounce(&self) -> Duration {
        self.debounce
    }

    /// Returns `true` when no events are waiting in the queue.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Returns the number of distinct pending `(category, path)` entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Enqueues or coalesces an event for `(category, path)` at timestamp `now`.
    pub fn push(&mut self, category: WatchCategory, path: PathBuf, removed: bool, now: Instant) {
        let deadline = now + self.debounce;
        self.pending
            .insert((category, path), PendingEntry { removed, deadline });
    }

    /// Returns the earliest pending debounce deadline, or `None` when idle.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pending.values().map(|entry| entry.deadline).min()
    }

    /// Drains all events whose deadline is `<= now` in deterministic order.
    pub fn drain_ready(&mut self, now: Instant) -> Vec<WatchEvent> {
        let ready_keys: Vec<(WatchCategory, PathBuf)> = self
            .pending
            .iter()
            .filter(|(_, entry)| entry.deadline <= now)
            .map(|(key, _)| key.clone())
            .collect();

        let mut events = Vec::with_capacity(ready_keys.len());
        for key in ready_keys {
            if let Some(entry) = self.pending.remove(&key) {
                let (category, path) = key;
                let event = match category {
                    WatchCategory::BufferFile => {
                        if entry.removed {
                            WatchEvent::BufferFileRemoved(path)
                        } else {
                            WatchEvent::BufferFileChanged(path)
                        }
                    }
                    WatchCategory::GitState => WatchEvent::GitStateChanged(path),
                    WatchCategory::ThemeFile => WatchEvent::ThemeChanged(path),
                    WatchCategory::ConfigFile => WatchEvent::ConfigChanged(path),
                    WatchCategory::TreeDir => WatchEvent::TreeDirChanged(path),
                };
                events.push(event);
            }
        }
        events
    }
}
