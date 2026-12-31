//! Shared quickfix and per-window location list structures.

use std::path::PathBuf;

use crate::coords::BufferRow;
use crate::editor::BufferId;

/// Diagnostic or match severity associated with a [`QuickfixEntry`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagSeverity {
    /// Fatal or compilation error.
    #[default]
    Error,
    /// Non-fatal warning.
    Warning,
    /// Informational diagnostic.
    Info,
    /// Style or optimization hint.
    Hint,
}

/// Single entry in a [`QuickfixList`] (global quickfix or window-local location list).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickfixEntry {
    /// Target file path.
    pub path: PathBuf,
    /// Optional open buffer identifier if already loaded.
    pub buffer_id: Option<BufferId>,
    /// 0-based target row.
    pub row: BufferRow,
    /// 0-based byte column within `row`.
    pub col: usize,
    /// Human-readable message or matched line summary.
    pub text: String,
    /// Severity classification.
    pub severity: DiagSeverity,
    /// Diagnostic code (`E0308`), if it has one.
    pub code: Option<String>,
}

/// Ordered list of diagnostic/search locations with a current cursor index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickfixList {
    entries: Vec<QuickfixEntry>,
    current: usize,
    title: Option<String>,
}

/// Per-window location list backed by [`QuickfixList`].
pub type LocationList = QuickfixList;

impl QuickfixList {
    /// Creates an empty [`QuickfixList`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the stored entries and resets the current selection to index `0`.
    pub fn set_entries(&mut self, entries: Vec<QuickfixEntry>) {
        self.entries = entries;
        self.current = 0;
    }

    /// Clears all entries and resets the title.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.current = 0;
        self.title = None;
    }

    /// Returns all entries in this list.
    #[must_use]
    pub fn entries(&self) -> &[QuickfixEntry] {
        &self.entries
    }

    /// All of them, to follow the text.
    pub(crate) const fn entries_mut(&mut self) -> &mut [QuickfixEntry] {
        self.entries.as_mut_slice()
    }

    /// Returns the number of entries in this list.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the list contains no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the 0-based index of the current entry.
    #[must_use]
    pub const fn current_index(&self) -> usize {
        self.current
    }

    /// Returns the optional list title.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Sets the optional list title.
    pub fn set_title(&mut self, title: Option<String>) {
        self.title = title;
    }

    /// Returns the currently selected entry, if any.
    #[must_use]
    pub fn current(&self) -> Option<&QuickfixEntry> {
        self.entries.get(self.current)
    }

    /// Advances to the next entry (`:cnext` / `:lnext`) if available.
    #[expect(
        clippy::should_implement_trait,
        reason = "cursor navigation paired with prev(), not a consuming Iterator"
    )]
    pub fn next(&mut self) -> Option<&QuickfixEntry> {
        if self.current + 1 >= self.entries.len() {
            return None;
        }
        self.current += 1;
        self.entries.get(self.current)
    }

    /// Moves to the previous entry (`:cprev` / `:lprev`) if available.
    pub fn prev(&mut self) -> Option<&QuickfixEntry> {
        if self.current == 0 || self.entries.is_empty() {
            return None;
        }
        self.current -= 1;
        self.entries.get(self.current)
    }

    /// Appends a single [`QuickfixEntry`] to the list.
    pub fn push(&mut self, entry: QuickfixEntry) {
        self.entries.push(entry);
    }

    /// Selects the first entry (`:cfirst` / `:lfirst`) if non-empty.
    pub fn first(&mut self) -> Option<&QuickfixEntry> {
        if self.entries.is_empty() {
            return None;
        }
        self.current = 0;
        self.entries.first()
    }

    /// Selects the last entry (`:clast` / `:llast`) if non-empty.
    pub fn last(&mut self) -> Option<&QuickfixEntry> {
        if self.entries.is_empty() {
            return None;
        }
        self.current = self.entries.len() - 1;
        self.entries.get(self.current)
    }

    /// Selects the entry at `idx` if within bounds.
    pub fn select(&mut self, idx: usize) -> Option<&QuickfixEntry> {
        if idx < self.entries.len() {
            self.current = idx;
            self.entries.get(idx)
        } else {
            None
        }
    }
}
