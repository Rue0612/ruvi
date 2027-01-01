//! How many lines differ from the index, as `gitsigns.nvim` counts them.

use crate::diff::DiffHunk;

/// Lines added, changed and removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GitCounts {
    /// Lines that are new.
    pub added: usize,
    /// Lines that replace others.
    pub changed: usize,
    /// Lines that are gone.
    pub removed: usize,
}

impl GitCounts {
    /// The counts of a file in which every one of `lines` is new.
    pub(super) const fn all_added(lines: usize) -> Self {
        Self {
            added: lines,
            changed: 0,
            removed: 0,
        }
    }

    /// Adds the lines of one change. Where a change has both old and new
    /// lines, those that pair up count as changed.
    pub(super) fn add(&mut self, hunk: &DiffHunk) {
        let paired = hunk.old_count.min(hunk.new_count);
        self.changed += paired;
        self.added += hunk.new_count - paired;
        self.removed += hunk.old_count - paired;
    }
}
