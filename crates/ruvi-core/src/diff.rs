//! Structural line and inline byte diff engine powered by `gix-imara-diff`.

use gix_imara_diff::{Algorithm, Diff, InternedInput};

use crate::coords::BufferRow;

/// Classification of a diff hunk between old and new buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiffHunkKind {
    /// Pure insertion into the new buffer.
    Add,
    /// Pure deletion from the old buffer.
    Delete,
    /// Replacement of lines between old and new buffers.
    Change,
}

/// Contiguous line-level diff hunk in 0-based buffer coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DiffHunk {
    /// 0-based start line in the old buffer.
    pub old_start: usize,
    /// Number of lines in the old buffer.
    pub old_count: usize,
    /// 0-based start line in the new buffer.
    pub new_start: usize,
    /// Number of lines in the new buffer.
    pub new_count: usize,
    /// Classification of the hunk.
    pub kind: DiffHunkKind,
}

/// Row classification used for side-by-side aligned diff panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiffRowKind {
    /// Unchanged line present in both buffers.
    Equal,
    /// Added line in the right pane (with filler in the left pane).
    Added,
    /// Deleted line in the left pane (with filler in the right pane).
    Deleted,
    /// Modified line present in both panes.
    Modified,
    /// Virtual filler row aligning unequal hunk heights.
    Filler,
}

/// Single visual alignment row pairing left and right buffer rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AlignedDiffRow {
    /// 0-based row in the left/old buffer, or `None` for a filler row.
    pub left_row: Option<BufferRow>,
    /// 0-based row in the right/new buffer, or `None` for a filler row.
    pub right_row: Option<BufferRow>,
    /// Diff classification of this aligned row.
    pub kind: DiffRowKind,
}

/// Computes line-level diff hunks between `old` and `new` using `gix_imara_diff` Histogram.
#[must_use]
pub fn compute_hunks(old: &str, new: &str) -> Vec<DiffHunk> {
    let input = InternedInput::new(old, new);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);

    diff.hunks()
        .map(|hunk| {
            let old_start = hunk.before.start as usize;
            let old_count = hunk.before.len();
            let new_start = hunk.after.start as usize;
            let new_count = hunk.after.len();
            let kind = match (old_count, new_count) {
                (0, _) => DiffHunkKind::Add,
                (_, 0) => DiffHunkKind::Delete,
                _ => DiffHunkKind::Change,
            };
            DiffHunk {
                old_start,
                old_count,
                new_start,
                new_count,
                kind,
            }
        })
        .collect()
}

/// Aligns left/right buffer rows across `hunks` with virtual filler rows.
#[must_use]
pub fn align_diff_rows(
    old_lines: usize,
    new_lines: usize,
    hunks: &[DiffHunk],
) -> Vec<AlignedDiffRow> {
    let mut rows = Vec::new();
    let mut old_idx = 0usize;
    let mut new_idx = 0usize;

    for hunk in hunks {
        while old_idx < hunk.old_start && new_idx < hunk.new_start {
            rows.push(AlignedDiffRow {
                left_row: Some(BufferRow(old_idx)),
                right_row: Some(BufferRow(new_idx)),
                kind: DiffRowKind::Equal,
            });
            old_idx += 1;
            new_idx += 1;
        }

        let common = hunk.old_count.min(hunk.new_count);
        for offset in 0..common {
            rows.push(AlignedDiffRow {
                left_row: Some(BufferRow(old_idx + offset)),
                right_row: Some(BufferRow(new_idx + offset)),
                kind: DiffRowKind::Modified,
            });
        }
        old_idx += common;
        new_idx += common;

        for offset in common..hunk.old_count {
            rows.push(AlignedDiffRow {
                left_row: Some(BufferRow(old_idx + (offset - common))),
                right_row: None,
                kind: DiffRowKind::Deleted,
            });
        }
        old_idx += hunk.old_count.saturating_sub(common);

        for offset in common..hunk.new_count {
            rows.push(AlignedDiffRow {
                left_row: None,
                right_row: Some(BufferRow(new_idx + (offset - common))),
                kind: DiffRowKind::Added,
            });
        }
        new_idx += hunk.new_count.saturating_sub(common);
    }

    while old_idx < old_lines && new_idx < new_lines {
        rows.push(AlignedDiffRow {
            left_row: Some(BufferRow(old_idx)),
            right_row: Some(BufferRow(new_idx)),
            kind: DiffRowKind::Equal,
        });
        old_idx += 1;
        new_idx += 1;
    }

    while old_idx < old_lines {
        rows.push(AlignedDiffRow {
            left_row: Some(BufferRow(old_idx)),
            right_row: None,
            kind: DiffRowKind::Deleted,
        });
        old_idx += 1;
    }

    while new_idx < new_lines {
        rows.push(AlignedDiffRow {
            left_row: None,
            right_row: Some(BufferRow(new_idx)),
            kind: DiffRowKind::Added,
        });
        new_idx += 1;
    }

    rows
}

/// Returns the first [`DiffHunk`] starting strictly after `current_row` (`]c`).
#[must_use]
pub fn next_hunk(hunks: &[DiffHunk], current_row: usize) -> Option<&DiffHunk> {
    hunks.iter().find(|h| h.new_start > current_row)
}

/// Returns the last [`DiffHunk`] starting strictly before `current_row` (`[c`).
#[must_use]
pub fn prev_hunk(hunks: &[DiffHunk], current_row: usize) -> Option<&DiffHunk> {
    hunks.iter().rfind(|h| h.new_start < current_row)
}

/// Computes inline changed byte ranges `(start, end)` between `old_line` and `new_line`.
#[must_use]
pub fn diff_inline_bytes(old_line: &str, new_line: &str) -> (Vec<(usize, usize)>, Vec<(usize, usize)>) {
    if old_line == new_line {
        return (Vec::new(), Vec::new());
    }
    let prefix = old_line
        .bytes()
        .zip(new_line.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let old_rem = &old_line.as_bytes()[prefix..];
    let new_rem = &new_line.as_bytes()[prefix..];
    let suffix = old_rem
        .iter()
        .rev()
        .zip(new_rem.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();

    let old_end = old_line.len().saturating_sub(suffix);
    let new_end = new_line.len().saturating_sub(suffix);
    let old_ranges = if prefix < old_end {
        vec![(prefix, old_end)]
    } else {
        Vec::new()
    };
    let new_ranges = if prefix < new_end {
        vec![(prefix, new_end)]
    } else {
        Vec::new()
    };
    (old_ranges, new_ranges)
}
