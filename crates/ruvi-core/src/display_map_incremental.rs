//! Incremental dirty-span, closed-fold normalization, and rope diff helpers
//! for [`super::DisplayMap`].

use ropey::Rope;

use super::FoldRegion;
use crate::tx::InputEdit;

/// Returns the disjoint, sorted, clamped closed folds that [`super::DisplayMap`] collapses.
pub(super) fn effective_closed_folds(
    folds: &[FoldRegion],
    line_count: usize,
) -> Vec<(usize, usize)> {
    let mut closed: Vec<(usize, usize)> = folds
        .iter()
        .map(|f| (f.start_row.0, f.end_row.0.min(line_count - 1)))
        .filter(|(s, e)| s < e)
        .collect();
    closed.sort_unstable();
    let mut out = Vec::with_capacity(closed.len());
    let mut fold_until: Option<usize> = None;
    for (start, end) in closed {
        if fold_until.is_some_and(|u| start <= u) {
            continue;
        }
        out.push((start, end));
        fold_until = Some(end);
    }
    out
}

/// Computes `(first, old_end, new_end)` directly from sequential [`InputEdit`]s,
/// expanded by one line on each boundary for `\r\n` safety.
pub(super) fn dirty_span_from_edits(
    edits: &[InputEdit],
    old_lines: usize,
    new_lines: usize,
) -> Option<(usize, usize, usize)> {
    let first_edit = edits.first()?;
    let mut first = first_edit.start_position.row;
    let mut old_end = first_edit.old_end_position.row;
    let mut new_end = first_edit.new_end_position.row;

    for edit in &edits[1..] {
        let start = edit.start_position.row;
        let oe = edit.old_end_position.row;
        let ne = edit.new_end_position.row;
        if start < first {
            first = start;
        }
        if oe > new_end {
            let extra = oe - new_end;
            old_end = old_end.checked_add(extra)?;
            new_end = oe;
        }
        new_end = new_end.checked_add(ne)?.checked_sub(oe)?;
    }

    let first = first.saturating_sub(1);
    let old_end = (old_end.min(old_lines - 1) + 1).min(old_lines - 1);
    let new_end = (new_end.min(new_lines - 1) + 1).min(new_lines - 1);
    if old_end < first || new_end < first || old_lines - old_end != new_lines - new_end {
        return None;
    }
    Some((first, old_end, new_end))
}

/// Expands `(first, old_end, new_end)` until no fold in `old_folds` or
/// `new_folds` straddles the boundaries and all prefix/suffix folds outside the
/// dirty span match identically (after shifting suffix folds by the row delta).
pub(super) fn expand_dirty_span_for_folds(
    first: &mut usize,
    old_end: &mut usize,
    new_end: &mut usize,
    old_folds: &[(usize, usize)],
    new_folds: &[(usize, usize)],
    old_lines: usize,
    new_lines: usize,
) -> bool {
    if old_folds.is_empty() && new_folds.is_empty() {
        return true;
    }
    let rows_grow = *new_end >= *old_end;
    let row_delta = (*new_end).abs_diff(*old_end);
    let shift = |r: usize| {
        if rows_grow {
            r.checked_add(row_delta)
        } else {
            r.checked_sub(row_delta)
        }
    };

    loop {
        let prev = (*first, *old_end, *new_end);
        for &(s, e) in old_folds.iter().chain(new_folds.iter()) {
            if s < *first && e >= *first {
                *first = s;
            }
        }
        for &(s, e) in old_folds {
            if s <= *old_end && e > *old_end {
                let grow = e - *old_end;
                *old_end += grow;
                *new_end += grow;
            }
        }
        for &(s, e) in new_folds {
            if s <= *new_end && e > *new_end {
                let grow = e - *new_end;
                *old_end += grow;
                *new_end += grow;
            }
        }
        if *old_end >= old_lines || *new_end >= new_lines {
            return false;
        }

        let (mut oi, mut ni) = (0, 0);
        while oi < old_folds.len()
            && old_folds[oi].1 < *first
            && ni < new_folds.len()
            && new_folds[ni].1 < *first
            && old_folds[oi] == new_folds[ni]
        {
            oi += 1;
            ni += 1;
        }
        if oi < old_folds.len() && old_folds[oi].1 < *first {
            *first = (*first).min(old_folds[oi].0);
        }
        if ni < new_folds.len() && new_folds[ni].1 < *first {
            *first = (*first).min(new_folds[ni].0);
        }

        let (mut ob, mut nb) = (old_folds.len(), new_folds.len());
        while ob > 0 && old_folds[ob - 1].0 > *old_end && nb > 0 && new_folds[nb - 1].0 > *new_end {
            let (os, oe) = old_folds[ob - 1];
            let (ns, ne) = new_folds[nb - 1];
            if shift(os) == Some(ns) && shift(oe) == Some(ne) {
                ob -= 1;
                nb -= 1;
            } else {
                break;
            }
        }
        if ob > 0 && old_folds[ob - 1].0 > *old_end {
            let grow = old_folds[ob - 1].1 - *old_end;
            *old_end += grow;
            *new_end += grow;
        }
        if nb > 0 && new_folds[nb - 1].0 > *new_end {
            let grow = new_folds[nb - 1].1 - *new_end;
            *old_end += grow;
            *new_end += grow;
        }

        if *old_end >= old_lines || *new_end >= new_lines {
            return false;
        }
        if (*first, *old_end, *new_end) == prev {
            return true;
        }
    }
}

#[cfg(test)]
std::thread_local! {
    static BYTE_SCAN_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn reset_byte_scan_calls() {
    BYTE_SCAN_CALLS.with(|c| c.set(0));
}

#[cfg(test)]
pub(super) fn byte_scan_calls() -> usize {
    BYTE_SCAN_CALLS.with(std::cell::Cell::get)
}

/// Number of leading bytes `a` and `b` share.
pub(super) fn common_prefix_bytes(a: &Rope, b: &Rope) -> usize {
    #[cfg(test)]
    BYTE_SCAN_CALLS.with(|c| c.set(c.get() + 1));
    let (mut ca, mut cb) = (a.chunks(), b.chunks());
    let (mut sa, mut sb): (&[u8], &[u8]) = (&[], &[]);
    let mut same = 0;
    loop {
        while sa.is_empty() {
            let Some(c) = ca.next() else { return same };
            sa = c.as_bytes();
        }
        while sb.is_empty() {
            let Some(c) = cb.next() else { return same };
            sb = c.as_bytes();
        }
        let k = sa.len().min(sb.len());
        if sa[..k] != sb[..k] {
            return same + sa.iter().zip(sb).take_while(|(x, y)| x == y).count();
        }
        same += k;
        sa = &sa[k..];
        sb = &sb[k..];
    }
}

/// Number of trailing bytes `a` and `b` share.
pub(super) fn common_suffix_bytes(a: &Rope, b: &Rope) -> usize {
    #[cfg(test)]
    BYTE_SCAN_CALLS.with(|c| c.set(c.get() + 1));
    let (mut ca, mut cb) = (
        a.chunks_at_byte(a.len_bytes()).0,
        b.chunks_at_byte(b.len_bytes()).0,
    );
    let (mut sa, mut sb): (&[u8], &[u8]) = (&[], &[]);
    let mut same = 0;
    loop {
        while sa.is_empty() {
            let Some(c) = ca.prev() else { return same };
            sa = c.as_bytes();
        }
        while sb.is_empty() {
            let Some(c) = cb.prev() else { return same };
            sb = c.as_bytes();
        }
        let k = sa.len().min(sb.len());
        let (ta, tb) = (&sa[sa.len() - k..], &sb[sb.len() - k..]);
        if ta != tb {
            return same
                + ta.iter()
                    .rev()
                    .zip(tb.iter().rev())
                    .take_while(|(x, y)| x == y)
                    .count();
        }
        same += k;
        sa = &sa[..sa.len() - k];
        sb = &sb[..sb.len() - k];
    }
}
