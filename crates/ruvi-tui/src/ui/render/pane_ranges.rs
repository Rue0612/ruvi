//! Normalized byte-range sets and monotonic cursors for pane rendering.
//!
//! Highlight ranges (`diff_inline`, `search_highlights`, `yank_highlights`,
//! `current_search_match`) may arrive unsorted, overlapping, out-of-bounds, or
//! misaligned with UTF-8 codepoint boundaries. Normalizing them once per buffer
//! row lets the visible grapheme loop test membership in amortized O(1) time.

use ruvi_core::coords::BufferRow;

/// Clamps `(raw_start, raw_end)` to `line.len()`, snaps start backward and end
/// forward to UTF-8 char boundaries, and returns `None` if empty or inverted.
pub(super) fn snap_byte_range(
    line: &str,
    raw_start: usize,
    raw_end: usize,
) -> Option<(usize, usize)> {
    let line_len = line.len();
    let mut s = raw_start.min(line_len);
    while s > 0 && !line.is_char_boundary(s) {
        s -= 1;
    }
    let mut e = raw_end.min(line_len);
    while e < line_len && !line.is_char_boundary(e) {
        e += 1;
    }
    (s < e).then_some((s, e))
}

/// Normalizes `raw` byte ranges for `line` into sorted, disjoint, non-empty,
/// UTF-8-aligned intervals stored in `out`.
pub(super) fn normalize_ranges(line: &str, raw: &[(usize, usize)], out: &mut Vec<(usize, usize)>) {
    out.clear();
    if raw.is_empty() {
        return;
    }
    out.extend(raw.iter().filter_map(|&(s, e)| snap_byte_range(line, s, e)));
    if out.len() <= 1 {
        return;
    }
    out.sort_unstable();
    let mut write = 0;
    for read in 1..out.len() {
        let (s, e) = out[read];
        if s <= out[write].1 {
            out[write].1 = out[write].1.max(e);
        } else {
            write += 1;
            out[write] = (s, e);
        }
    }
    out.truncate(write + 1);
}

/// Monotonic cursor over a sorted, disjoint slice of `(start, end)` byte ranges.
pub(super) struct RangeCursor<'a> {
    ranges: &'a [(usize, usize)],
    idx: usize,
}

impl<'a> RangeCursor<'a> {
    /// Creates a cursor positioned at the first range that could overlap `start_byte`.
    pub(super) fn new(ranges: &'a [(usize, usize)], start_byte: usize) -> Self {
        let idx = if start_byte == 0 || ranges.is_empty() {
            0
        } else {
            ranges.partition_point(|&(_, end)| end <= start_byte)
        };
        Self { ranges, idx }
    }

    /// Returns whether `[abs_byte, abs_byte + byte_len)` overlaps any range.
    /// Callers must pass non-decreasing `abs_byte` values.
    pub(super) fn contains(&mut self, abs_byte: usize, byte_len: usize) -> bool {
        let g_end = abs_byte.saturating_add(byte_len);
        while let Some(&(_, end)) = self.ranges.get(self.idx) {
            if end <= abs_byte {
                self.idx += 1;
            } else {
                break;
            }
        }
        self.ranges
            .get(self.idx)
            .is_some_and(|&(start, end)| g_end > start && abs_byte < end)
    }
}

/// Per-buffer-row cache of normalized highlight ranges, reused across wrapped
/// continuation rows of the same logical line.
#[derive(Default)]
pub(super) struct RowHighlightCache {
    row: Option<BufferRow>,
    inline: Vec<(usize, usize)>,
    search: Vec<(usize, usize)>,
    yank: Vec<(usize, usize)>,
    cur_search: Option<(usize, usize)>,
}

impl RowHighlightCache {
    /// Ensures the cache holds normalized ranges for `buffer_row`.
    pub(super) fn prepare(
        &mut self,
        buffer_row: BufferRow,
        line: &str,
        inline_raw: &[(usize, usize)],
        search_raw: &[(usize, usize)],
        yank_raw: &[(usize, usize)],
        cur_search_raw: Option<(usize, usize)>,
    ) {
        if self.row == Some(buffer_row) {
            return;
        }
        self.row = Some(buffer_row);
        normalize_ranges(line, inline_raw, &mut self.inline);
        normalize_ranges(line, search_raw, &mut self.search);
        normalize_ranges(line, yank_raw, &mut self.yank);
        self.cur_search = cur_search_raw.and_then(|(s, e)| snap_byte_range(line, s, e));
    }

    /// Creates monotonic cursors positioned at `seg_start` for the cached row.
    pub(super) fn cursors(
        &self,
        seg_start: usize,
    ) -> (
        RangeCursor<'_>,
        RangeCursor<'_>,
        RangeCursor<'_>,
        Option<(usize, usize)>,
    ) {
        (
            RangeCursor::new(&self.inline, seg_start),
            RangeCursor::new(&self.search, seg_start),
            RangeCursor::new(&self.yank, seg_start),
            self.cur_search,
        )
    }
}
