//! Structural line and inline byte diff engine powered by `similar`.

use std::time::{Duration, Instant};

use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};

use crate::coords::BufferRow;

/// How long one comparison may look for small hunks. Real files take well
/// under a millisecond, and a wait this short is hardly noticed.
const TIME_LIMIT: Duration = Duration::from_millis(200);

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

/// Computes line-level diff hunks between `old` and `new`.
///
/// The texts can come from anybody, so the search has a time limit (decision
/// 0077). Past it, the hunks are still right, but larger than they need to be.
#[must_use]
pub fn compute_hunks(old: &str, new: &str) -> Vec<DiffHunk> {
    compute_hunks_until(old, new, Instant::now() + TIME_LIMIT)
}

fn compute_hunks_until(old: &str, new: &str, deadline: Instant) -> Vec<DiffHunk> {
    let old: Vec<&str> = old.split_inclusive('\n').collect();
    let new: Vec<&str> = new.split_inclusive('\n').collect();
    let ops = capture_diff_slices_deadline(Algorithm::Histogram, &old, &new, Some(deadline));

    let mut hunks: Vec<DiffHunk> = Vec::new();
    for op in ops.iter().filter(|op| op.tag() != DiffTag::Equal) {
        let (old, new) = (op.old_range(), op.new_range());
        match hunks.last_mut() {
            // Changes with no equal line between them are one hunk.
            Some(last)
                if last.old_start + last.old_count == old.start
                    && last.new_start + last.new_count == new.start =>
            {
                last.old_count += old.len();
                last.new_count += new.len();
                last.kind = hunk_kind(last.old_count, last.new_count);
            }
            _ => hunks.push(DiffHunk {
                old_start: old.start,
                old_count: old.len(),
                new_start: new.start,
                new_count: new.len(),
                kind: hunk_kind(old.len(), new.len()),
            }),
        }
    }
    hunks
}

const fn hunk_kind(old_count: usize, new_count: usize) -> DiffHunkKind {
    match (old_count, new_count) {
        (0, _) => DiffHunkKind::Add,
        (_, 0) => DiffHunkKind::Delete,
        _ => DiffHunkKind::Change,
    }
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

/// Returns the number of diff lines in `text` as [`compute_hunks`] counts them.
///
/// Returns `0` for `""` and `text.lines().count()` otherwise (a trailing `'\n'`
/// does not add an extra empty trailing line).
#[must_use]
pub fn diff_line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.lines().count()
    }
}

/// Returns the first [`DiffHunk`] starting strictly after `current_row` (`]c`).
#[must_use]
pub fn next_hunk(hunks: &[DiffHunk], current_row: usize) -> Option<&DiffHunk> {
    next_hunk_for_side(hunks, current_row, false)
}

/// Returns the last [`DiffHunk`] starting strictly before `current_row` (`[c`).
#[must_use]
pub fn prev_hunk(hunks: &[DiffHunk], current_row: usize) -> Option<&DiffHunk> {
    prev_hunk_for_side(hunks, current_row, false)
}

/// Returns the first [`DiffHunk`] starting strictly after `current_row` on the selected side.
#[must_use]
pub fn next_hunk_for_side(
    hunks: &[DiffHunk],
    current_row: usize,
    is_old: bool,
) -> Option<&DiffHunk> {
    hunks.iter().find(|h| {
        let start = if is_old { h.old_start } else { h.new_start };
        start > current_row
    })
}

/// Returns the last [`DiffHunk`] starting strictly before `current_row` on the selected side.
#[must_use]
pub fn prev_hunk_for_side(
    hunks: &[DiffHunk],
    current_row: usize,
    is_old: bool,
) -> Option<&DiffHunk> {
    hunks.iter().rfind(|h| {
        let start = if is_old { h.old_start } else { h.new_start };
        start < current_row
    })
}

/// Byte range `(start, end)` within a single UTF-8 line.
pub type ByteRange = (usize, usize);

/// Computes inline changed byte ranges `(start, end)` between `old_line` and `new_line`.
///
/// All returned byte boundaries are snapped to valid UTF-8 `char_boundary` positions
/// with `start <= end`.
#[must_use]
pub fn diff_inline_bytes(old_line: &str, new_line: &str) -> (Vec<ByteRange>, Vec<ByteRange>) {
    if old_line == new_line {
        return (Vec::new(), Vec::new());
    }
    let mut prefix = old_line
        .bytes()
        .zip(new_line.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while prefix > 0 && (!old_line.is_char_boundary(prefix) || !new_line.is_char_boundary(prefix)) {
        prefix -= 1;
    }

    let old_rem = &old_line.as_bytes()[prefix..];
    let new_rem = &new_line.as_bytes()[prefix..];
    let suffix = old_rem
        .iter()
        .rev()
        .zip(new_rem.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();

    let mut old_end = old_line.len().saturating_sub(suffix).max(prefix);
    let mut new_end = new_line.len().saturating_sub(suffix).max(prefix);
    while old_end < old_line.len() && !old_line.is_char_boundary(old_end) {
        old_end += 1;
    }
    while new_end < new_line.len() && !new_line.is_char_boundary(new_end) {
        new_end += 1;
    }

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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn inline_diff_handles_multibyte_utf8_boundaries_without_panic() {
        // "café" vs "cafè": both share leading 0xC3 byte of 'é'/'è'
        let (old_r, new_r) = diff_inline_bytes("café", "cafè");
        assert_eq!(old_r, vec![(3, 5)]);
        assert_eq!(new_r, vec![(3, 5)]);
        assert_eq!(&"café"[old_r[0].0..old_r[0].1], "é");
        assert_eq!(&"cafè"[new_r[0].0..new_r[0].1], "è");

        // 4-byte emoji sharing prefix & suffix bytes: "a🦀b" vs "a🚀b"
        let (old_e, new_e) = diff_inline_bytes("a🦀b", "a🚀b");
        assert_eq!(old_e, vec![(1, 5)]);
        assert_eq!(new_e, vec![(1, 5)]);
        assert_eq!(&"a🦀b"[old_e[0].0..old_e[0].1], "🦀");
        assert_eq!(&"a🚀b"[new_e[0].0..new_e[0].1], "🚀");
    }

    #[test]
    fn diff_line_count_matches_the_lines_of_a_hunk() {
        for sample in ["\n", "a", "a\n", "a\nb", "a\nb\n", "a\n\nb\n"] {
            let hunks = compute_hunks("", sample);
            assert_eq!(hunks.len(), 1, "sample={sample:?}");
            assert_eq!(
                diff_line_count(sample),
                hunks[0].new_count,
                "sample={sample:?}"
            );
        }
        assert_eq!(compute_hunks("", ""), Vec::new());
        assert_eq!(diff_line_count(""), 0);
    }

    #[test]
    fn a_missing_last_line_break_is_a_change() {
        let hunks = compute_hunks("a\nb\n", "a\nb");
        assert_eq!(hunks.len(), 1);
        assert_eq!(
            (hunks[0].old_start, hunks[0].kind),
            (1, DiffHunkKind::Change)
        );
    }

    /// `old` with `hunks` applied, or `None` when a line outside them differs.
    fn applied(old: &str, new: &str, hunks: &[DiffHunk]) -> Option<String> {
        let old: Vec<&str> = old.split_inclusive('\n').collect();
        let new: Vec<&str> = new.split_inclusive('\n').collect();
        let (mut text, mut old_at, mut new_at) = (String::new(), 0, 0);
        for hunk in hunks {
            let equal = old.get(old_at..hunk.old_start)?;
            if new.get(new_at..hunk.new_start)? != equal {
                return None;
            }
            text.extend(equal.iter().copied());
            old_at = hunk.old_start + hunk.old_count;
            new_at = hunk.new_start + hunk.new_count;
            text.extend(new.get(hunk.new_start..new_at)?.iter().copied());
        }
        let rest = old.get(old_at..)?;
        text.extend(rest.iter().copied());
        (new.get(new_at..)? == rest).then_some(text)
    }

    #[test]
    fn align_diff_rows_and_two_sided_hunk_navigation() {
        let old = "one\ntwo\nthree\n";
        let new = "one\nTWO\nadded\nthree\n";
        let hunks = compute_hunks(old, new);
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].old_start, 1);
        assert_eq!(hunks[0].old_count, 1);
        assert_eq!(hunks[0].new_start, 1);
        assert_eq!(hunks[0].new_count, 2);

        let aligned = align_diff_rows(diff_line_count(old), diff_line_count(new), &hunks);
        assert_eq!(aligned.len(), 4);
        assert_eq!(aligned[0].kind, DiffRowKind::Equal);
        assert_eq!(aligned[1].kind, DiffRowKind::Modified);
        assert_eq!(aligned[2].kind, DiffRowKind::Added);
        assert_eq!(aligned[2].left_row, None);
        assert_eq!(aligned[3].kind, DiffRowKind::Equal);

        assert_eq!(next_hunk_for_side(&hunks, 0, true), Some(&hunks[0]));
        assert_eq!(next_hunk_for_side(&hunks, 1, true), None);
        assert_eq!(prev_hunk_for_side(&hunks, 2, false), Some(&hunks[0]));
        assert_eq!(prev_hunk_for_side(&hunks, 1, false), None);
    }

    proptest! {
        #[test]
        fn prop_hunks_turn_old_into_new_with_and_without_time(
            old in "([a-d]?\r?\n){0,40}[a-d]?",
            new in "([a-d]?\r?\n){0,40}[a-d]?",
        ) {
            let now = Instant::now();
            for deadline in [now, now + TIME_LIMIT] {
                let hunks = compute_hunks_until(&old, &new, deadline);
                prop_assert_eq!(applied(&old, &new, &hunks), Some(new.clone()));
            }
        }

        #[test]
        fn prop_diff_inline_bytes_always_returns_valid_utf8_boundaries(
            a in "\\PC{0,32}",
            b in "\\PC{0,32}",
        ) {
            let (old_ranges, new_ranges) = diff_inline_bytes(&a, &b);
            for (s, e) in old_ranges {
                prop_assert!(s <= e);
                prop_assert!(e <= a.len());
                prop_assert!(a.is_char_boundary(s));
                prop_assert!(a.is_char_boundary(e));
            }
            for (s, e) in new_ranges {
                prop_assert!(s <= e);
                prop_assert!(e <= b.len());
                prop_assert!(b.is_char_boundary(s));
                prop_assert!(b.is_char_boundary(e));
            }
        }
    }
}
